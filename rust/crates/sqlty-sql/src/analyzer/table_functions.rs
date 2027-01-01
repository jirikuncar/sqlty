use sqlparser::ast::{
    DataType, Expr, Function, FunctionArg, FunctionArgExpr, FunctionArgumentList,
    FunctionArguments, Ident, ObjectName, SelectItem, TableAlias, Visit,
};

use crate::catalog::FunctionReturn;

use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::expr::from_sql_type;
use super::facts::Facts;
use super::functions::{arg_list, function_name, is_aggregate_call};
use super::inference::{operand, rows_rules, RowShape, RowsRule};
use super::misplaced_calls::any_call;
use super::names::{rename_columns, table_key};
use super::sources::Scope;
use super::typed::Typed;

use super::Inferred;
use crate::column::{any_nullable, Column, Nulls};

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
                Nulls::NON_NULL,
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

impl Analyzer<'_> {
    pub(super) fn is_set_returning(&self, func: &Function) -> bool {
        let count = arg_list(&func.args).len();
        match self
            .schema
            .function(&table_key(&func.name, self.dialect), count)
        {
            Some(FunctionReturn::Scalar(_) | FunctionReturn::Row(..)) => false,
            Some(_) => true,
            None => rows_rules(&function_name(func), self.dialect).any(|rule| rule.set),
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

    pub(super) fn calls_set_returning<V: Visit>(&self, node: &V) -> bool {
        any_call(node, |_, func| self.is_set_returning(func))
    }

    fn rows_rule(&self, name: &str, args: &[&Expr], scope: &Scope) -> Inferred<Option<RowShape>> {
        let mut rules = rows_rules(name, self.dialect);
        let typed = match args.first() {
            Some(first) if rules.clone().any(RowsRule::reads) => self.expr(first, scope)?,
            _ => Typed::UNKNOWN,
        };
        let first = operand(typed.sql());
        Ok({ rules.find(|rule| rule.applies(first)) }.map(|rule| rule.shape))
    }

    pub(super) fn builtin_rows(
        &self,
        name: &str,
        args: &[&Expr],
        scope: &Scope,
        facts: &Facts,
    ) -> Inferred<Option<FunctionRows>> {
        let scalar = |column: Column| FunctionRows {
            columns: vec![column],
            scalar: true,
        };
        let named = |columns: Vec<Column>| FunctionRows {
            columns,
            scalar: false,
        };
        let typed = |name: &str, sql: &str, nulls| {
            Column::from_typed(name.to_string(), from_sql_type(sql, self.dialect), nulls)
        };
        let of = |arg: &Expr| self.nullability(arg, scope, facts);
        let filling = match name {
            "jsonb_populate_record"
            | "json_populate_record"
            | "jsonb_populate_recordset"
            | "json_populate_recordset" => args.get(1),
            _ => args.first(),
        };
        let non_null = self.non_null_over(|| any_nullable(args.iter().map(|arg| of(arg))));
        let nullable = self.null_over(
            || filling.map_or(non_null, |arg| of(arg)),
            || Nulls::NON_NULL,
        );
        let shape = self.rows_rule(&name.to_uppercase(), args, scope)?;
        if let Some(RowShape::Columns(columns)) = shape {
            return Ok(Some(named(
                columns
                    .iter()
                    .map(|column| match (column.sql, column.nullable) {
                        (None, _) => Column::unknown(column.name),
                        (Some(sql), true) => typed(column.name, sql, nullable),
                        (Some(sql), false) => typed(column.name, sql, non_null),
                    })
                    .collect(),
            )));
        }
        if !matches!(self.dialect, SqlDialect::Postgres(_)) {
            return Ok(None);
        }
        Ok(match name {
            "unnest" => {
                let constructed: Vec<_> = args
                    .iter()
                    .map(|arg| self.constructed_elements(arg, scope, facts))
                    .collect();
                let lengths = || {
                    constructed
                        .iter()
                        .map(|array| array.and_then(|(length, _)| length))
                };
                let longest = lengths().flatten().max();
                let padded = args.len() > 1 && lengths().any(|length| length != longest);
                let mut columns = Vec::new();
                for (arg, array) in args.iter().zip(&constructed) {
                    let typed = self.unnested_typed(self.expr(arg, scope)?.sql());
                    let composite = typed.sql().and_then(|sql| self.composite_fields(sql));
                    let nullability = match array {
                        Some(_) if composite.is_some() => nullable,
                        Some((_, nullability)) if !padded => *nullability,
                        Some((length, _)) if length.is_some() && *length < longest => nullable,
                        Some((_, nullability)) => any_nullable([*nullability, non_null]).may_miss(),
                        None => self.null_over(|| of(arg), || Nulls::NON_NULL),
                    };
                    columns.push(Column::from_typed(name.to_string(), typed, nullability));
                }
                Some(FunctionRows {
                    scalar: columns.len() == 1,
                    columns,
                })
            }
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
                                .map(|field| field.column(self.dialect, nullable))
                                .collect(),
                        )
                    })
            }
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
                if is_aggregate_call(&call, self.dialect)
                    || self
                        .function_rule(&name.to_uppercase(), args, scope)?
                        .is_none()
                {
                    return Ok(None);
                }
                let typed = self.expr(&call, scope)?;
                let named =
                    typed.is_known() || matches!(shape, Some(RowShape::Scalar { nullable: false }));
                (named && typed.sql() != Some("RECORD")).then(|| {
                    let nullability = match shape {
                        Some(RowShape::Scalar { nullable: false }) => non_null,
                        _ => self.nullability(&call, scope, facts),
                    };
                    scalar(Column::from_typed(name.to_string(), typed, nullability))
                })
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
