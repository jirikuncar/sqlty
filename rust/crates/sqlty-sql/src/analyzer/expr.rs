use std::rc::Rc;

use sqlparser::ast::{
    AccessExpr, BinaryOperator, CaseWhen, DataType, Expr, Function, FunctionArgumentClause,
    FunctionArguments, Ident, ObjectName, Subscript, UnaryOperator, Value,
};

use crate::catalog::{fold, FunctionReturn, SchemaColumn};
use crate::diagnostics::{Rule, NO_HOST_TYPE};
use sqlparser::ast::Spanned;
use sqlparser::tokenizer::Span;

use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::functions::{arg_list, extract_type, positional_args};
use super::inference::{
    extension_name, function_rules, FunctionRule, FunctionType, Nested, Returns,
};
use super::memo::{first_column, Reporting};
use super::names::{split_access, table_key};
use super::nested::DUCKDB;
use super::operators::OperandTyping;
use super::sources::Scope;
use super::sql_type::is_unmapped_builtin;
use super::sql_type::{array_element, type_base};
use super::type_algebra::{
    category, common_of, common_type, constant, operand_type, python_kind, strip, unmatched,
    value_set,
};
use super::typed::Typed;
use super::versions::added;
use super::{decimal_type, Inferred};
use crate::catalog::{Extensions, Server};
use crate::column::Column;
use crate::signatures::signatures;

pub(super) fn range_element(sql_type: &str) -> Option<&'static str> {
    Some(match range_kind(sql_type)? {
        "INT4" => "INT",
        "INT8" => "BIGINT",
        "NUM" => "DECIMAL",
        "TS" => "TIMESTAMP",
        "TSTZ" => "TIMESTAMPTZ",
        "DATE" => "DATE",
        _ => return None,
    })
}

pub(super) fn range_kind(sql_type: &str) -> Option<&str> {
    let base = type_base(sql_type);
    base.strip_suffix("MULTIRANGE")
        .or_else(|| base.strip_suffix("RANGE"))
}

pub(super) fn known(python_type: &str) -> Inferred<Typed> {
    Ok(Typed::python_only(python_type))
}

pub(super) fn from_sql_type(sql_type: &str, dialect: SqlDialect) -> Typed {
    Typed::of_sql(sql_type, dialect)
}

impl<'a> Analyzer<'a> {
    pub(super) fn array_of(&self, elem: &str) -> Typed {
        let sql = format!("ARRAY<{elem}>");
        let typed = from_sql_type(&sql, self.dialect);
        match self.element_typed(Some(&sql)).python {
            Some(python) if typed.python.as_deref() == Some("list") => {
                Typed::new(Some(format!("list[{python}]")), Some(sql))
            }
            _ => typed,
        }
    }

    pub(super) fn element_typed(&self, array: Option<&str>) -> Typed {
        array
            .and_then(array_element)
            .map_or(Typed::UNKNOWN, |elem| self.named_typed(elem))
    }

    pub(super) fn named_typed(&self, elem: &str) -> Typed {
        match self.schema.user_type(&elem.to_lowercase()) {
            Some(user) if user.python_type.is_some() => Typed::with_values(
                user.python_type.clone(),
                Some(elem.to_string()),
                user.values.clone(),
            ),
            _ => from_sql_type(elem, self.dialect),
        }
    }

    pub(super) fn unnested_typed(&self, mut array: Option<&str>) -> Typed {
        while let Some(inner) = array
            .and_then(array_element)
            .filter(|e| e.starts_with("ARRAY<"))
        {
            array = Some(inner);
        }
        self.element_typed(array)
    }

    fn field_typed(&self, composite: Option<&str>, field: &Ident) -> Result<Typed, String> {
        let Some((name, fields)) = composite.and_then(|name| self.composite_fields(name)) else {
            return Ok(Typed::UNKNOWN);
        };
        if is_field_star(field) {
            return Ok(Typed::UNKNOWN);
        }
        let field = fold(field, self.dialect);
        match fields.iter().find(|col| col.name == field) {
            Some(col) => Ok(col.typed(self.dialect)),
            None => Err(format!("type `{name}` has no field `{field}`")),
        }
    }

    pub(super) fn composite_fields(&self, composite: &str) -> Option<(String, &[SchemaColumn])> {
        let name = composite.to_lowercase();
        let fields = self.schema.composite(&name).or_else(|| {
            (matches!(self.dialect, SqlDialect::Postgres(_)))
                .then(|| self.schema.table(&name))
                .flatten()
        })?;
        Some((name, fields))
    }

    fn defines_type(&self, data_type: &DataType) -> bool {
        matches!(data_type, DataType::Custom(name, _) if self.schema.defines_type(&table_key(name, self.dialect)))
    }

    fn user_function(&self, name: &ObjectName, args: &FunctionArguments) -> Typed {
        match self
            .schema
            .function(&table_key(name, self.dialect), arg_list(args).len())
        {
            Some(
                FunctionReturn::Scalar(typed)
                | FunctionReturn::SetOf(typed)
                | FunctionReturn::Row(typed, _),
            ) => typed.clone().into(),
            _ => Typed::UNKNOWN,
        }
    }

    #[recursive::recursive]
    pub(super) fn expr(&self, expr: &Expr, scope: &Scope) -> Inferred<Typed> {
        let typed = self.expr_typed(expr, scope)?;
        Ok(self.in_dialect(expr, typed))
    }

    pub(super) fn operator_typed(
        &self,
        (expr, left, op, right): (&Expr, &Expr, &BinaryOperator, &Expr),
        typed: OperandTyping<'_>,
    ) -> Inferred<Typed> {
        let _at = self.diag.enabled().then(|| self.diag.at(name_span(expr)));
        let result = self.binary_op_by(left, op, right, typed)?;
        Ok(self.in_dialect(expr, result))
    }

    fn in_dialect(&self, expr: &Expr, typed: Typed) -> Typed {
        if self.dialect == SqlDialect::ClickHouse
            && typed.sql() == Some("BOOLEAN")
            && clickhouse_uint8(expr)
        {
            from_sql_type("UTINYINT", self.dialect)
        } else {
            typed
        }
    }

    fn expr_typed(&self, expr: &Expr, scope: &Scope) -> Inferred<Typed> {
        let _at = self.diag.enabled().then(|| self.diag.at(name_span(expr)));
        match expr {
            Expr::Cast { data_type, .. } => Ok(self.cast_typed(data_type)),
            Expr::Convert {
                data_type: Some(data_type),
                is_try: false,
                ..
            } => Ok(self.cast_typed(data_type)),
            Expr::Convert {
                expr: inner,
                data_type: None,
                charset: Some(charset),
                ..
            } => {
                let typed = self.expr(inner, scope)?;
                let (kind, sql_type) = if is_binary_charset(charset) {
                    ("bytes", "VARBINARY")
                } else {
                    ("str", "TEXT")
                };
                Ok(if python_kind(&typed) == Some(kind) {
                    typed
                } else {
                    from_sql_type(sql_type, self.dialect)
                })
            }
            Expr::TypedString(typed) => Ok(self.cast_typed(&typed.data_type)),
            Expr::Nested(inner) => self.expr(inner, scope),
            Expr::Array(array) => self.array_typed(array.elem.iter(), scope),
            Expr::CompoundFieldAccess { root, access_chain } => {
                self.access_typed(root, access_chain, scope)
            }
            Expr::UnaryOp {
                op: op @ (UnaryOperator::Minus | UnaryOperator::Plus),
                expr: inner,
            } => match crate::values::constant(expr) {
                Some(negative) => Ok(constant(negative)),
                None => {
                    let typed = self.expr(inner, scope)?;
                    Ok(match self.prefix_rule_of(op, &typed) {
                        Some(rule) => self.prefixed(rule, typed),
                        None => strip(typed, self.dialect),
                    })
                }
            },
            Expr::AtTimeZone { timestamp, .. }
                if matches!(self.dialect, SqlDialect::Postgres(_)) =>
            {
                let typed = self.expr(timestamp, scope)?;
                let untyped = matches!(
                    timestamp.as_ref(),
                    Expr::Value(value)
                        if matches!(value.value, Value::SingleQuotedString(_) | Value::Null)
                );
                Ok(match operand_type(&typed) {
                    _ if untyped => from_sql_type("TIMESTAMP", self.dialect),
                    Some("TIMESTAMP") => from_sql_type("TIMESTAMPTZ", self.dialect),
                    Some("TIMESTAMPTZ" | "DATE") => from_sql_type("TIMESTAMP", self.dialect),
                    Some("TIME" | "TIMETZ") => from_sql_type("TIMETZ", self.dialect),
                    _ => Typed::UNKNOWN,
                })
            }
            Expr::Ceil { expr: inner, .. } | Expr::Floor { expr: inner, .. } => {
                let typed = self.expr(inner, scope)?;
                let returns = match self.dialect {
                    SqlDialect::MySql(_) => Returns::Integral,
                    SqlDialect::Sqlite if python_kind(&typed) == Some("int") => Returns::Arg(0),
                    _ => Returns::Real,
                };
                self.function_type_of(returns, &[inner], &[Some(typed), None], scope)
            }
            Expr::Extract { .. } if self.dialect == SqlDialect::Sqlite => {
                let message = "SQLite has no EXTRACT; use strftime".to_string();
                self.diag.record(Rule::RejectedQuery, message);
                Ok(Typed::UNKNOWN)
            }
            Expr::Extract { field, .. } => Ok(extract_type(self.dialect, field)
                .map_or(Typed::UNKNOWN, |sql| from_sql_type(sql, self.dialect))),
            Expr::Prefixed { prefix, .. } if matches!(self.dialect, SqlDialect::MySql(_)) => {
                Ok(from_sql_type(
                    if prefix.value.eq_ignore_ascii_case("_binary") {
                        "VARBINARY"
                    } else {
                        "TEXT"
                    },
                    self.dialect,
                ))
            }
            Expr::MatchAgainst { .. } => Ok(from_sql_type("DOUBLE", self.dialect)),
            Expr::Identifier(ident) => Ok(match self.bare_call(ident, scope) {
                Some(FunctionRule {
                    result: FunctionType::Sql(sql),
                    ..
                }) => from_sql_type(sql, self.dialect),
                _ => self.column_expr(expr, std::slice::from_ref(ident), scope),
            }),
            Expr::CompoundIdentifier(parts) => Ok(self.column_expr(expr, parts, scope)),
            Expr::Value(value) => self.value_typed(&value.value),
            Expr::Exists { .. }
            | Expr::In { .. }
            | Expr::MemberOf(_)
            | Expr::Between { .. }
            | Expr::Like { .. }
            | Expr::ILike { .. }
            | Expr::SimilarTo { .. }
            | Expr::RLike { .. }
            | Expr::AnyOp { .. }
            | Expr::AllOp { .. }
            | Expr::IsNull(_)
            | Expr::IsNotNull(_)
            | Expr::IsTrue(_)
            | Expr::IsNotTrue(_)
            | Expr::IsFalse(_)
            | Expr::IsNotFalse(_)
            | Expr::IsUnknown(_)
            | Expr::IsNotUnknown(_)
            | Expr::IsDistinctFrom(..)
            | Expr::IsNotDistinctFrom(..)
            | Expr::IsJson { .. }
            | Expr::IsNormalized { .. }
            | Expr::UnaryOp {
                op: UnaryOperator::Not,
                ..
            } => Ok(from_sql_type("BOOLEAN", self.dialect)),
            Expr::Interval(_) => Ok(from_sql_type("INTERVAL", self.dialect)),
            Expr::Tuple(_) if matches!(self.dialect, SqlDialect::Postgres(_)) => {
                Ok(from_sql_type("RECORD", self.dialect))
            }
            Expr::Tuple(fields) if self.dialect == DUCKDB => {
                self.nested_type(Nested::Row, &fields.iter().collect::<Vec<_>>(), scope)
            }
            Expr::Dictionary(fields) => self.dictionary_typed(fields, scope),
            Expr::BinaryOp { left, op, right } => self.binary_op(left, op, right, scope),
            Expr::UnaryOp { op, expr: inner } => self.prefix_op(op, inner, scope),
            Expr::Trim { .. } if self.dialect == SqlDialect::Sqlite => {
                Ok(from_sql_type("TEXT", self.dialect))
            }
            Expr::Trim { expr: inner, .. }
            | Expr::Substring { expr: inner, .. }
            | Expr::Overlay { expr: inner, .. } => {
                self.function_type(Returns::Text(0), &[inner.as_ref()], scope)
            }
            Expr::Collate { expr: inner, .. } => self.expr(inner, scope),
            Expr::Position { .. } => Ok(from_sql_type("INT", self.dialect)),
            Expr::Subquery(query) => {
                Ok(
                    first_column(&self.subquery_columns(query, scope, Reporting::Record))?
                        .map_or(Typed::UNKNOWN, Column::typed),
                )
            }
            Expr::Case {
                operand: None,
                conditions,
                else_result,
                ..
            } => self.case_typed(conditions, else_result.as_deref(), scope),
            Expr::Case {
                operand: Some(operand),
                conditions,
                else_result,
                ..
            } => {
                let searched: Vec<CaseWhen> = conditions
                    .iter()
                    .map(|when| CaseWhen {
                        condition: Expr::BinaryOp {
                            left: operand.clone(),
                            op: BinaryOperator::Eq,
                            right: Box::new(when.condition.clone()),
                        },
                        result: when.result.clone(),
                    })
                    .collect();
                self.case_typed(&searched, else_result.as_deref(), scope)
            }
            Expr::Function(func) => self.call_typed(func, scope),
            _ => Ok(Typed::UNKNOWN),
        }
    }

    pub(super) fn cast_typed(&self, data_type: &DataType) -> Typed {
        let (sql_type, python_type, values) = self.schema.resolve_type(data_type, self.dialect);
        let typed = match python_type {
            Some(_) if matches!(data_type, DataType::Enum(..)) => {
                from_sql_type(&sql_type, self.dialect)
            }
            Some(python_type) => Typed::with_values(Some(python_type), Some(sql_type), values),
            None => from_sql_type(&sql_type, self.dialect),
        };
        if !typed.is_known() && self.diag.enabled() {
            let builtin = is_unmapped_builtin(data_type, self.dialect);
            if (self.schema.is_empty() && !builtin) || self.defines_type(data_type) {
                self.diag.explain_silently();
            } else {
                self.diag.record(
                    Rule::UnknownType,
                    format!("type `{data_type}` has no {NO_HOST_TYPE}"),
                );
            }
        }
        typed
    }

    pub(super) fn array_typed<'e>(
        &self,
        elems: impl Iterator<Item = &'e Expr>,
        scope: &Scope,
    ) -> Inferred<Typed> {
        let mut common: Option<Typed> = None;
        for elem in elems {
            if matches!(elem, Expr::Value(value) if matches!(value.value, Value::Null)) {
                continue;
            }
            let typed = self.expr(elem, scope)?;
            common = match common {
                _ if typed == Typed::UNKNOWN => None,
                Some(common) => common_type(common, typed, self.dialect),
                None => Some(typed),
            };
            if common.is_none() {
                return Ok(Typed::UNKNOWN);
            }
        }
        let elem =
            common.and_then(|typed| typed.sql().or_else(|| category(&typed)).map(String::from));
        Ok(elem.map_or(Typed::UNKNOWN, |elem| self.array_of(&elem)))
    }

    fn access_typed(
        &self,
        root: &Expr,
        access_chain: &[AccessExpr],
        scope: &Scope,
    ) -> Inferred<Typed> {
        let (root, chain) = split_access(root, access_chain);
        let mark = self.diag.mark();
        let mut typed = self.expr(&root, scope)?;
        let postgres = matches!(self.dialect, SqlDialect::Postgres(_));
        let mut in_run = false;
        for (at, access) in chain.iter().enumerate() {
            let subscript = matches!(access, AccessExpr::Subscript(_));
            let continued = std::mem::replace(&mut in_run, postgres && subscript);
            typed = match access {
                AccessExpr::Subscript(Subscript::Index { .. })
                    if postgres && operand_type(&typed) == Some("JSONB") =>
                {
                    from_sql_type("JSONB", self.dialect)
                }
                AccessExpr::Subscript(_) if continued => typed,
                AccessExpr::Subscript(_) if postgres => {
                    let sliced = chain[at..]
                        .iter()
                        .map_while(|access| match access {
                            AccessExpr::Subscript(subscript) => Some(subscript),
                            AccessExpr::Dot(_) => None,
                        })
                        .any(|subscript| matches!(subscript, Subscript::Slice { .. }));
                    if sliced {
                        typed
                    } else {
                        self.unnested_typed(typed.sql())
                    }
                }
                AccessExpr::Subscript(Subscript::Index { index }) => {
                    self.subscripted(&typed, index)
                }
                AccessExpr::Subscript(Subscript::Slice { .. }) if self.dialect == DUCKDB => {
                    self.decayed(typed)
                }
                AccessExpr::Subscript(Subscript::Slice { .. }) => typed,
                AccessExpr::Dot(Expr::Identifier(field)) if self.dialect == DUCKDB => {
                    self.struct_field(&typed, field)
                }
                AccessExpr::Dot(Expr::Identifier(field)) => {
                    match self.field_typed(typed.sql(), field) {
                        Ok(typed) => typed,
                        Err(message) => {
                            self.diag.rewind(mark);
                            self.diag.record(Rule::UnknownColumn, message);
                            return Ok(Typed::UNKNOWN);
                        }
                    }
                }
                AccessExpr::Dot(_) => Typed::UNKNOWN,
            };
        }
        let mut column = root.as_ref();
        while let Expr::Nested(inner) = column {
            column = inner;
        }
        if typed.python.is_some()
            && matches!(column, Expr::Identifier(_) | Expr::CompoundIdentifier(_))
        {
            self.diag.rewind(mark);
        }
        Ok(typed)
    }

    fn value_typed(&self, value: &Value) -> Inferred<Typed> {
        match value {
            Value::Number(number, _) if number.contains(['e', 'E']) => {
                known(if matches!(self.dialect, SqlDialect::Postgres(_)) {
                    decimal_type(self.dialect)
                } else {
                    "float"
                })
            }
            Value::Number(number, _) if number.contains('.') => known(match self.dialect {
                SqlDialect::ClickHouse => "float",
                dialect => decimal_type(dialect),
            }),
            Value::Number(number, _) => Ok(number.parse().map_or_else(
                |_| match self.dialect {
                    SqlDialect::Postgres(_) => Typed::python_only(decimal_type(self.dialect)),
                    SqlDialect::MySql(_) if number.parse::<u64>().is_err() => {
                        Typed::python_only(decimal_type(self.dialect))
                    }
                    _ => Typed::python_only("int"),
                },
                |n| match self.dialect {
                    SqlDialect::COCKROACHDB => Typed {
                        sql: Some(Rc::from("BIGINT")),
                        ..constant(crate::values::Value::Int(n))
                    },
                    _ => constant(crate::values::Value::Int(n)),
                },
            )),
            Value::Boolean(_) => known("bool"),
            Value::Null | Value::Placeholder(_) => Ok(Typed::UNKNOWN),
            Value::SingleQuotedString(text) => {
                Ok(constant(crate::values::Value::Str(text.clone())))
            }
            Value::HexStringLiteral(hex) if hex.starts_with("0x") => {
                let message = format!("hex literal too big: {hex}");
                self.diag.record(Rule::RejectedQuery, message);
                Ok(Typed::UNKNOWN)
            }
            Value::HexStringLiteral(_) | Value::SingleQuotedByteStringLiteral(_) => {
                Ok(from_sql_type(
                    match (self.dialect, value) {
                        (SqlDialect::COCKROACHDB, Value::HexStringLiteral(_)) => "VARBINARY",
                        (SqlDialect::Postgres(_), _) => "BIT",
                        _ => "VARBINARY",
                    },
                    self.dialect,
                ))
            }
            _ => known("str"),
        }
    }

    fn case_typed(
        &self,
        conditions: &[CaseWhen],
        else_result: Option<&Expr>,
        scope: &Scope,
    ) -> Inferred<Typed> {
        let mut results = Vec::new();
        let mut skipped = self.clone();
        for when in conditions {
            let learned = skipped.learn(&when.condition, true, scope);
            if learned.limits_values() {
                let mut inner = skipped.clone();
                inner.facts = skipped.facts.with(learned);
                results.push(inner.expr(&when.result, scope)?);
            } else {
                results.push(skipped.expr(&when.result, scope)?);
            }
            let rest = skipped.learn_skipped(&when.condition, scope);
            if rest.limits_values() {
                skipped.facts = skipped.facts.with(rest);
            }
        }
        if let Some(expr) = else_result {
            results.push(skipped.expr(expr, scope)?);
        }
        if matches!(self.dialect, SqlDialect::Postgres(_)) {
            let mut ordered = results.clone();
            if else_result.is_some() {
                ordered.rotate_right(1);
            }
            let first = common_of(ordered, self.dialect);
            let common = match common_of(results.iter().cloned(), self.dialect) {
                Some(common) if first.as_ref().is_some_and(|first| first.sql != common.sql) => {
                    first
                }
                common => common,
            };
            if let Some(common) = common {
                return Ok(common);
            }
        }
        if let Some(common) = common_of(results.iter().cloned(), self.dialect) {
            return Ok(common);
        }
        if self.reject_unmatched("CASE", &results) {
            return Ok(Typed::UNKNOWN);
        }
        let first = results.first().cloned().unwrap_or(Typed::UNKNOWN);
        Ok(if value_set(&first).is_some() {
            strip(first, self.dialect)
        } else {
            first
        })
    }

    pub(super) fn reject_unmatched(&self, what: &str, types: &[Typed]) -> bool {
        let Some((a, b)) =
            unmatched(types).filter(|_| matches!(self.dialect, SqlDialect::Postgres(_)))
        else {
            return false;
        };
        let message = format!(
            "{} cannot match {what} types {a} and {b}",
            self.dialect.database()
        );
        self.diag.record(Rule::RejectedQuery, message);
        true
    }

    fn call_typed(&self, func: &Function, scope: &Scope) -> Inferred<Typed> {
        if self.diag.enabled() {
            self.check_arguments(func);
        }
        let name = self.builtin_name(&func.name);
        if let (FunctionArguments::Subquery(query), "ARRAY", SqlDialect::Postgres(_)) =
            (&func.args, name.as_str(), self.dialect)
        {
            let columns = self.subquery_columns(query, scope, Reporting::Record);
            let elem = first_column(&columns)?
                .map(Column::typed)
                .and_then(|typed| typed.sql().or_else(|| category(&typed)).map(String::from));
            return Ok(elem.map_or(Typed::UNKNOWN, |elem| self.array_of(&elem)));
        }
        if let FunctionArguments::List(list) = &func.args {
            let returning = list.clauses.iter().find_map(|clause| match clause {
                FunctionArgumentClause::JsonReturningClause(returning) => {
                    Some(&returning.data_type)
                }
                _ => None,
            });
            if let Some(data_type) = returning {
                let typed = self.cast_typed(data_type);
                self.check_json_returning(func, &typed);
                return Ok(typed);
            }
        }
        let args = positional_args(&func.args);
        if matches!(self.dialect, SqlDialect::Postgres(_))
            && self.diag.enabled()
            && !args.is_empty()
        {
            let mut typed = Vec::with_capacity(args.len());
            for arg in &args {
                typed.push(match shallow(arg, 3) {
                    true => self.expr(arg, scope)?,
                    false => Typed::UNKNOWN,
                });
            }
            self.check_argument_types(func, &typed);
            self.check_elements(func, &args, &typed);
        }
        if self.dialect == SqlDialect::Sqlite
            && matches!(name.as_str(), "MIN" | "MAX")
            && args.len() >= 2
        {
            return self.function_type(Returns::FirstKnown, &args, scope);
        }
        let arg = args.first().copied();
        if let Some((rule, typed)) = self.function_rule(&name, &args, scope)? {
            #[expect(clippy::expect_used, reason = "a rule reads the arguments it types")]
            let at = |position: usize| {
                let read: &Option<Typed> = &typed[position];
                read.clone()
                    .expect("a rule reads the argument it is typed by")
            };
            let argument = || at(0);
            return Ok(match rule.result {
                FunctionType::Sql(sql) => from_sql_type(sql, self.dialect),
                FunctionType::Any => Typed::python_only("typing.Any"),
                FunctionType::Unknown => Typed::UNKNOWN,
                FunctionType::Argument(position) => at(position),
                FunctionType::ArgumentAs(sql) => {
                    let typed = argument();
                    Typed::with_values(
                        typed.python().map(String::from),
                        Some(sql.to_string()),
                        typed.values,
                    )
                }
                FunctionType::Code => self.sum(argument(), arg, scope)?,
                FunctionType::Returns(Returns::Nested(Nested::Struct)) => {
                    self.struct_pack(&func.args, scope)?
                }
                FunctionType::Returns(returns) => {
                    self.function_type_of(returns, &args, &typed, scope)?
                }
            });
        }
        match name.as_str() {
            "PERCENTILE_CONT" | "PERCENTILE_DISC" | "MODE" if !func.within_group.is_empty() => {
                let ordered = self.expr(&func.within_group[0].expr, scope)?;
                let typed = match name.as_str() {
                    "PERCENTILE_CONT" if operand_type(&ordered) == Some("INTERVAL") => ordered,
                    "PERCENTILE_CONT" => from_sql_type("DOUBLE", self.dialect),
                    _ => strip(ordered, self.dialect),
                };
                Ok(match (arg, typed.sql()) {
                    (Some(Expr::Array(_)), Some(sql)) if name != "MODE" => {
                        from_sql_type(&format!("ARRAY<{sql}>"), self.dialect)
                    }
                    (Some(Expr::Array(_)), _) if name != "MODE" => Typed::UNKNOWN,
                    _ => typed,
                })
            }
            _ => Ok(self.user_call_typed(func)),
        }
    }

    fn user_call_typed(&self, func: &Function) -> Typed {
        let typed = self.user_function(&func.name, &func.args);
        if typed.python.is_none() && self.diag.enabled() {
            let name = self.builtin_name(&func.name);
            let rules = function_rules(&name);
            if self.schema.is_empty()
                || self
                    .schema
                    .defines_function(&table_key(&func.name, self.dialect))
                || self.too_new(&name, rules)
            {
                self.diag.explain_silently();
            } else {
                let extension = rules
                    .iter()
                    .filter(|rule| {
                        rule.available(
                            self.dialect,
                            Server {
                                extensions: Extensions(u32::MAX),
                                oldest: 0,
                            },
                        )
                    })
                    .find_map(|rule| extension_name(rule.extension));
                let hint = extension.map_or(String::new(), |name| {
                    format!("; it comes with `CREATE EXTENSION {name}`, which the schema lacks")
                });
                self.diag.record(
                    Rule::UnknownFunction,
                    format!(
                        "function `{}` is not known to sqlty, so its result is untyped{hint}",
                        self.display_name(&func.name)
                    ),
                );
            }
        }
        typed
    }

    fn too_new(&self, name: &str, rules: &[FunctionRule]) -> bool {
        let server = self.schema.server();
        let any_version = Server {
            oldest: 0,
            ..server
        };
        self.unreleased(name)
            || rules
                .iter()
                .any(|rule| rule.available(self.dialect, any_version))
                && !rules
                    .iter()
                    .any(|rule| rule.available(self.dialect, server))
    }

    pub(super) fn unreleased(&self, name: &str) -> bool {
        let oldest = self.schema.server().oldest;
        oldest != 0 && added(self.dialect, name) > oldest
    }

    pub(super) fn missing(&self, name: &str) -> bool {
        matches!(self.dialect, SqlDialect::MARIADB | SqlDialect::COCKROACHDB)
            && signatures(self.dialect, name).is_empty()
    }
}

fn clickhouse_uint8(expr: &Expr) -> bool {
    use BinaryOperator::{
        And, Eq, Gt, GtEq, Lt, LtEq, NotEq, Or, PGRegexIMatch, PGRegexMatch, PGRegexNotIMatch,
        PGRegexNotMatch, Xor,
    };
    match expr {
        Expr::Nested(inner) => clickhouse_uint8(inner),
        Expr::BinaryOp {
            op: And | Or | Xor,
            left,
            right,
        } => clickhouse_uint8(left) || clickhouse_uint8(right),
        Expr::UnaryOp {
            op: UnaryOperator::Not,
            expr: inner,
        } => clickhouse_uint8(inner),
        Expr::BinaryOp {
            op:
                Eq | NotEq | Lt | LtEq | Gt | GtEq | PGRegexMatch | PGRegexIMatch | PGRegexNotMatch
                | PGRegexNotIMatch,
            ..
        }
        | Expr::In { .. }
        | Expr::Between { .. }
        | Expr::Like { .. }
        | Expr::ILike { .. }
        | Expr::IsNull(_)
        | Expr::IsNotNull(_)
        | Expr::IsDistinctFrom(..)
        | Expr::IsNotDistinctFrom(..)
        | Expr::Exists { .. } => true,
        Expr::Value(value) => matches!(value.value, Value::Number(..)),
        _ => false,
    }
}

pub(super) fn is_binary_charset(charset: &ObjectName) -> bool {
    charset.to_string().eq_ignore_ascii_case("binary")
}

pub(super) fn is_field_star(field: &Ident) -> bool {
    field.value == "*" && field.quote_style == Some('"')
}

fn name_span(expr: &Expr) -> Span {
    match expr {
        Expr::Identifier(ident) => ident.span,
        Expr::CompoundIdentifier(parts) => Span::union_iter(parts.iter().map(|part| part.span)),
        Expr::Function(function) => function.name.span(),
        _ => Span::empty(),
    }
}

fn shallow(expr: &Expr, depth: usize) -> bool {
    match expr {
        Expr::Identifier(_) | Expr::CompoundIdentifier(_) | Expr::Value(_) => true,
        Expr::Function(func) => {
            matches!(&func.args, FunctionArguments::None)
                || matches!(&func.args, FunctionArguments::List(list) if list.args.is_empty())
        }
        Expr::Cast { expr, .. } | Expr::Nested(expr) => depth > 0 && shallow(expr, depth - 1),
        Expr::Array(array) => depth > 0 && array.elem.iter().all(|e| shallow(e, depth - 1)),
        _ => false,
    }
}
