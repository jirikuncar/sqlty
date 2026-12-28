use sqlparser::ast::{
    DataType, Expr, Function, FunctionArg, FunctionArgExpr, FunctionArgumentList,
    FunctionArguments, Ident, ObjectName, SelectItem, TableAlias,
};

use crate::catalog::FunctionReturn;

use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::expr::from_sql_type;
use super::facts::Facts;
use super::functions::{arg_list, function_name, is_aggregate_call, positional_args};
use super::inference::Returns;
use super::names::{rename_columns, table_key};
use super::pg_record_functions::record_columns;
use super::sources::Scope;
use super::typed::Typed;

use super::Inferred;
use crate::column::{Column, Nullability};

pub(super) struct FunctionRows {
    pub(super) columns: Vec<Column>,
    pub(super) scalar: bool,
}

impl FunctionRows {
    pub(super) fn named(
        mut self,
        alias: Option<&TableAlias>,
        ordinality: bool,
        dialect: SqlDialect,
    ) -> Vec<Column> {
        if ordinality {
            self.columns.push(Column::from_typed(
                "ordinality".to_string(),
                from_sql_type("BIGINT", dialect),
                Nullability::NonNull,
            ));
        }
        if let Some(alias) = alias {
            if self.scalar && alias.columns.is_empty() {
                self.columns[0].name = alias.name.value.to_lowercase();
            }
            rename_columns(&mut self.columns, alias, dialect);
        }
        self.columns
    }
}

const SET_RETURNING: &[&str] = &[
    "GENERATE_SERIES",
    "GENERATE_SUBSCRIPTS",
    "UNNEST",
    "REGEXP_MATCHES",
    "REGEXP_SPLIT_TO_TABLE",
    "STRING_TO_TABLE",
    "JSON_ARRAY_ELEMENTS",
    "JSON_ARRAY_ELEMENTS_TEXT",
    "JSONB_ARRAY_ELEMENTS",
    "JSONB_ARRAY_ELEMENTS_TEXT",
    "JSON_EACH",
    "JSON_EACH_TEXT",
    "JSONB_EACH",
    "JSONB_EACH_TEXT",
    "JSON_OBJECT_KEYS",
    "JSONB_OBJECT_KEYS",
    "JSONB_PATH_QUERY",
    "JSONB_PATH_QUERY_TZ",
];

impl Analyzer<'_> {
    pub(super) fn is_set_returning(&self, func: &Function) -> bool {
        let count = arg_list(&func.args).len();
        match self
            .schema
            .function(&table_key(&func.name, self.dialect), count)
        {
            Some(FunctionReturn::Scalar(_) | FunctionReturn::Row(..)) => false,
            Some(_) => true,
            None => SET_RETURNING.contains(&function_name(func).as_str()),
        }
    }

    pub(super) fn set_returning_items(&self, items: &[SelectItem]) -> usize {
        items
            .iter()
            .filter(|item| match item {
                SelectItem::UnnamedExpr(expr)
                | SelectItem::ExprWithAlias { expr, .. }
                | SelectItem::ExprWithAliases { expr, .. } => self.calls_set_returning(expr),
                _ => false,
            })
            .count()
    }

    fn calls_set_returning(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Function(func) => {
                self.is_set_returning(func)
                    || positional_args(&func.args)
                        .into_iter()
                        .any(|arg| self.calls_set_returning(arg))
            }
            Expr::Nested(inner)
            | Expr::Cast { expr: inner, .. }
            | Expr::UnaryOp { expr: inner, .. }
            | Expr::Collate { expr: inner, .. } => self.calls_set_returning(inner),
            Expr::BinaryOp { left, right, .. } => {
                self.calls_set_returning(left) || self.calls_set_returning(right)
            }
            Expr::CompoundFieldAccess { root, .. } => self.calls_set_returning(root),
            _ => false,
        }
    }

    pub(super) fn builtin_rows(
        &self,
        name: &str,
        args: &[&Expr],
        scope: &Scope,
    ) -> Inferred<Option<FunctionRows>> {
        let column = |name: &str, sql: &str, nullability| {
            Column::from_typed(
                name.to_string(),
                from_sql_type(sql, self.dialect),
                nullability,
            )
        };
        let scalar = |column: Column| FunctionRows {
            columns: vec![column],
            scalar: true,
        };
        let named = |columns: Vec<Column>| FunctionRows {
            columns,
            scalar: false,
        };
        let (non_null, nullable) = (Nullability::NonNull, Nullability::Nullable);
        if self.dialect == SqlDialect::Sqlite {
            return Ok(match name {
                "json_each" | "json_tree" | "jsonb_each" | "jsonb_tree" => Some(named(vec![
                    Column::unknown("key"),
                    Column::unknown("value"),
                    column("type", "TEXT", non_null),
                    Column::unknown("atom"),
                    column("id", "BIGINT", non_null),
                    column("parent", "BIGINT", nullable),
                    column("fullkey", "TEXT", non_null),
                    column("path", "TEXT", non_null),
                ])),
                _ => None,
            });
        }
        if !matches!(self.dialect, SqlDialect::Postgres(_)) {
            return Ok(None);
        }
        Ok(match name {
            "generate_series" => Some(scalar(Column::from_typed(
                name.to_string(),
                self.function_type(Returns::Series, args, scope)?,
                non_null,
            ))),
            "unnest" if args.len() == 1 && self.expr(args[0], scope)?.sql() == Some("TSVECTOR") => {
                Some(named(vec![
                    column("lexeme", "TEXT", non_null),
                    column("positions", "ARRAY<SMALLINT>", nullable),
                    column("weights", "ARRAY<TEXT>", nullable),
                ]))
            }
            "pg_input_error_info" => Some(named(
                ["message", "detail", "hint", "sql_error_code"]
                    .into_iter()
                    .map(|name| column(name, "TEXT", nullable))
                    .collect(),
            )),
            "unnest" => {
                let mut columns = Vec::new();
                for arg in args {
                    let typed = self.unnested_typed(self.expr(arg, scope)?.sql());
                    columns.push(Column::from_typed(name.to_string(), typed, nullable));
                }
                Some(FunctionRows {
                    scalar: columns.len() == 1,
                    columns,
                })
            }
            "regexp_split_to_table" | "jsonb_object_keys" | "json_object_keys" => {
                Some(scalar(column(name, "TEXT", non_null)))
            }
            "jsonb_path_query" | "jsonb_path_query_tz" => {
                Some(scalar(column(name, "JSONB", non_null)))
            }
            "jsonb_array_elements" => Some(named(vec![column("value", "JSONB", non_null)])),
            "json_array_elements" => Some(named(vec![column("value", "JSON", non_null)])),
            "jsonb_array_elements_text" | "json_array_elements_text" => {
                Some(named(vec![column("value", "TEXT", nullable)]))
            }
            "jsonb_each" => Some(named(vec![
                column("key", "TEXT", non_null),
                column("value", "JSONB", non_null),
            ])),
            "json_each" => Some(named(vec![
                column("key", "TEXT", non_null),
                column("value", "JSON", non_null),
            ])),
            "jsonb_populate_record"
            | "json_populate_record"
            | "jsonb_populate_recordset"
            | "json_populate_recordset" => {
                let Some(Expr::Cast {
                    data_type: DataType::Custom(row_type, _),
                    ..
                }) = args.first()
                else {
                    return Ok(None);
                };
                let key = table_key(row_type, self.dialect);
                self.schema
                    .table(&key)
                    .or_else(|| self.schema.composite(&key))
                    .map(|fields| {
                        named(
                            fields
                                .iter()
                                .map(|field| {
                                    Column::from_typed(
                                        field.name.clone(),
                                        field.typed(self.dialect),
                                        nullable,
                                    )
                                })
                                .collect(),
                        )
                    })
            }
            "jsonb_each_text" | "json_each_text" => Some(named(vec![
                column("key", "TEXT", non_null),
                column("value", "TEXT", nullable),
            ])),
            _ if let Some(columns) = record_columns(name) => Some(named(
                columns
                    .iter()
                    .map(|&(column_name, sql)| column(column_name, sql, nullable))
                    .collect(),
            )),
            _ => {
                let call = Expr::Function(Function {
                    name: ObjectName::from(vec![Ident::new(name)]),
                    uses_odbc_syntax: false,
                    parameters: FunctionArguments::None,
                    args: FunctionArguments::List(FunctionArgumentList {
                        duplicate_treatment: None,
                        args: args
                            .iter()
                            .map(|&arg| FunctionArg::Unnamed(FunctionArgExpr::Expr(arg.clone())))
                            .collect(),
                        clauses: Vec::new(),
                    }),
                    filter: None,
                    null_treatment: None,
                    over: None,
                    within_group: Vec::new(),
                });
                if is_aggregate_call(&call)
                    || self
                        .function_rule(&name.to_uppercase(), args, scope)?
                        .is_none()
                {
                    return Ok(None);
                }
                let typed = self.expr(&call, scope)?;
                let typed = self.host_typed(typed);
                if typed == Typed::UNKNOWN || typed.sql() == Some("RECORD") {
                    return Ok(None);
                }
                if !typed.is_known() {
                    self.explain_untyped(&call, typed.sql());
                }
                let nullability = self.nullability(&call, scope, &Facts::default());
                Some(scalar(Column::from_typed(
                    name.to_string(),
                    typed,
                    nullability,
                )))
            }
        })
    }
}

pub(super) fn table_args(args: &[FunctionArg]) -> Vec<&Expr> {
    args.iter()
        .map_while(|arg| match arg {
            FunctionArg::Unnamed(FunctionArgExpr::Expr(expr)) => Some(expr),
            _ => None,
        })
        .collect()
}
