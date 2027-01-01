use sqlparser::ast::helpers::attached_token::AttachedToken;
use sqlparser::ast::{
    BinaryOperator, DataType, Expr, FunctionArg, FunctionArgExpr, FunctionArguments, UnaryOperator,
    Value,
};

use crate::json::{JsonField, JsonShape, JsonValue};

use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::functions::{arg_list, positional_args};
use super::memo::{first_column, Reporting};
use super::names::object_name;
use super::resolve::ColumnRef;
use super::sources::Scope;

use super::inference::TypeName;
use super::kind::Kind;
use super::sql_type::{array_element, type_base};
use super::type_algebra::strip;
use super::typed::{Host, Typed};
use super::Inferred;
use crate::column::{Column, Nullability};

const MAX_DEPTH: usize = 8;

fn is_json_type(data_type: &DataType) -> bool {
    matches!(data_type, DataType::JSON | DataType::JSONB)
}

fn star_row(args: &FunctionArguments) -> Option<Expr> {
    match arg_list(args) {
        [FunctionArg::Unnamed(FunctionArgExpr::QualifiedWildcard(name))] => Some(
            Expr::QualifiedWildcard(name.clone(), AttachedToken::empty()),
        ),
        _ => None,
    }
}

fn string_literal(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Nested(inner) => string_literal(inner),
        Expr::Cast { expr: inner, .. } => string_literal(inner),
        Expr::Value(value) => match &value.value {
            Value::SingleQuotedString(text) => Some(text),
            _ => None,
        },
        _ => None,
    }
}

pub(super) fn is_null_literal(expr: &Expr) -> bool {
    match expr {
        Expr::Nested(inner) => is_null_literal(inner),
        Expr::Value(value) => matches!(value.value, Value::Null),
        _ => false,
    }
}

fn index_literal(expr: &Expr) -> Option<i64> {
    match expr {
        Expr::Nested(inner) => index_literal(inner),
        Expr::Value(value) => match &value.value {
            Value::Number(number, _) => number.parse().ok(),
            _ => None,
        },
        Expr::UnaryOp {
            op: UnaryOperator::Minus,
            expr: inner,
        } => index_literal(inner).map(|index| -index),
        _ => None,
    }
}

fn path_keys(expr: &Expr) -> Option<Vec<String>> {
    match expr {
        Expr::Nested(inner) => path_keys(inner),
        Expr::Array(array) => array
            .elem
            .iter()
            .map(|elem| string_literal(elem).map(str::to_string))
            .collect(),
        _ => {
            let text = string_literal(expr)?.trim();
            let inner = text.strip_prefix('{')?.strip_suffix('}')?;
            if inner.trim().is_empty() {
                return Some(Vec::new());
            }
            Some(
                inner
                    .split(',')
                    .map(|key| key.trim().trim_matches('"').to_string())
                    .collect(),
            )
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Extracted {
    pub(super) shape: JsonShape,
    pub(super) missing: bool,
    pub(super) null: bool,
}

impl Extracted {
    const UNKNOWN: Extracted = Extracted {
        shape: JsonShape::Any,
        missing: true,
        null: true,
    };
}

fn extract(base: &JsonShape, op: &BinaryOperator, right: &Expr) -> Extracted {
    match (op, string_literal(right), index_literal(right)) {
        (BinaryOperator::HashArrow, ..) => {
            path_keys(right).map_or(Extracted::UNKNOWN, |keys| follow(base, &keys))
        }
        (_, Some(key), _) => member(base, key),
        (_, None, Some(_)) => element(base),
        _ => Extracted::UNKNOWN,
    }
}

fn member(base: &JsonShape, key: &str) -> Extracted {
    match base {
        JsonShape::Object(fields) => {
            fields
                .iter()
                .find(|field| field.name == key)
                .map_or(Extracted::UNKNOWN, |field| Extracted {
                    shape: field.value.shape.clone(),
                    missing: field.optional,
                    null: field.value.nullable,
                })
        }
        JsonShape::Map(value) => Extracted {
            shape: value.shape.clone(),
            missing: true,
            null: value.nullable,
        },
        _ => Extracted::UNKNOWN,
    }
}

fn element(base: &JsonShape) -> Extracted {
    match base {
        JsonShape::Array(value) => Extracted {
            shape: value.shape.clone(),
            missing: true,
            null: value.nullable,
        },
        _ => Extracted::UNKNOWN,
    }
}

fn follow(base: &JsonShape, keys: &[String]) -> Extracted {
    let start = Extracted {
        shape: base.clone(),
        missing: false,
        null: false,
    };
    keys.iter().fold(start, |seen, key| {
        let next = match seen.shape {
            JsonShape::Array(_) if key.parse::<i64>().is_ok() => element(&seen.shape),
            JsonShape::Object(_) | JsonShape::Map(_) => member(&seen.shape, key),
            _ => Extracted::UNKNOWN,
        };
        Extracted {
            shape: next.shape,
            missing: seen.missing || seen.null || next.missing,
            null: next.null,
        }
    })
}

fn unify_all(values: impl IntoIterator<Item = JsonShape>) -> JsonShape {
    values
        .into_iter()
        .reduce(|a, b| a.unify(&b))
        .unwrap_or(JsonShape::Any)
}

impl<'a> Analyzer<'a> {
    pub(super) fn column_json(
        &self,
        expr: &Expr,
        sql_type: Option<&str>,
        scope: &Scope,
    ) -> Inferred<Option<JsonShape>> {
        if !matches!(self.dialect, SqlDialect::Postgres(_) | SqlDialect::MySql(_))
            || !matches!(sql_type.map(type_base), Some("JSON" | "JSONB"))
        {
            return Ok(None);
        }
        let shape = self.json_shape(expr, scope)?;
        Ok((shape != JsonShape::Any).then_some(shape))
    }

    #[recursive::recursive]
    fn json_shape(&self, expr: &Expr, scope: &Scope) -> Inferred<JsonShape> {
        match expr {
            Expr::Nested(inner) => self.json_shape(inner, scope),
            Expr::Cast {
                expr: inner,
                data_type,
                ..
            } if is_json_type(data_type) => self.json_operand(inner, scope),
            Expr::Identifier(_) | Expr::CompoundIdentifier(_) => Ok(self.column_shape(expr, scope)),
            Expr::Subquery(query) => {
                Ok(
                    first_column(&self.subquery_columns(query, scope, Reporting::Record))?
                        .and_then(|col| col.json.clone())
                        .unwrap_or(JsonShape::Any),
                )
            }
            Expr::BinaryOp {
                left,
                op: op @ (BinaryOperator::Arrow | BinaryOperator::HashArrow),
                right,
            } => Ok(extract(&self.json_shape(left, scope)?, op, right).shape),
            Expr::Case {
                operand,
                conditions,
                else_result,
                ..
            } => {
                let mut skipped = self.facts.clone();
                let mut shapes = Vec::new();
                for when in conditions {
                    let condition = match operand.as_deref() {
                        Some(operand) => Expr::BinaryOp {
                            left: Box::new(operand.clone()),
                            op: BinaryOperator::Eq,
                            right: Box::new(when.condition.clone()),
                        },
                        None => when.condition.clone(),
                    };
                    if !is_null_literal(&when.result) {
                        let mut inner = self.clone();
                        inner.facts = skipped.with(self.learn(&condition, true, scope));
                        inner.facts.present(self.row_guards(&condition, scope));
                        shapes.push(inner.json_operand(&when.result, scope)?);
                    }
                    let unmatched = self.learn_not_true(&condition, scope, &skipped);
                    skipped = skipped.and(unmatched);
                }
                if let Some(result) = else_result.as_deref().filter(|e| !is_null_literal(e)) {
                    let mut inner = self.clone();
                    inner.facts = skipped;
                    shapes.push(inner.json_operand(result, scope)?);
                }
                Ok(unify_all(shapes))
            }
            Expr::Function(func) if func.over.is_none() => {
                let name = self.builtin_name(&func.name);
                let row = star_row(&func.args);
                let args = match &row {
                    Some(row) => vec![row],
                    None => positional_args(&func.args),
                };
                match &func.filter {
                    Some(filter) => {
                        let mut inner = self.clone();
                        inner.facts = self.facts.with(self.learn(filter, true, scope));
                        inner.facts.present(self.row_guards(filter, scope));
                        inner.json_function(&name, &args, scope)
                    }
                    None => self.json_function(&name, &args, scope),
                }
            }
            _ => Ok(JsonShape::Any),
        }
    }

    pub(super) fn extracted(
        &self,
        op: &BinaryOperator,
        right: &Expr,
        base: impl FnOnce() -> Typed,
        shape: impl FnOnce() -> JsonShape,
    ) -> Option<Extracted> {
        let extracts = matches!(op, BinaryOperator::Arrow | BinaryOperator::HashArrow)
            && matches!(self.dialect, SqlDialect::Postgres(_))
            && is_json(&base());
        extracts.then(|| extract(&shape(), op, right))
    }

    pub(super) fn json_extract(&self, expr: &Expr, scope: &Scope) -> Option<Extracted> {
        if let Expr::Function(func) = expr {
            let name = self.builtin_name(&func.name);
            let args = positional_args(&func.args);
            return match (name.as_str(), args.split_first()) {
                ("JSONB_EXTRACT_PATH" | "JSON_EXTRACT_PATH", Some((base, keys)))
                    if matches!(self.dialect, SqlDialect::Postgres(_)) && func.over.is_none() =>
                {
                    self.extract_path(base, keys, scope).ok()
                }
                _ => None,
            };
        }
        let Expr::BinaryOp { left, op, right } = expr else {
            return None;
        };
        let base = || {
            let Ok(typed) = self.expr(left, scope);
            typed
        };
        self.extracted(op, right, base, || self.shape_of(left, scope))
    }

    pub(super) fn shape_of(&self, expr: &Expr, scope: &Scope) -> JsonShape {
        let Ok(shape) = self.json_shape(expr, scope);
        shape
    }

    fn extract_path(&self, base: &Expr, keys: &[&Expr], scope: &Scope) -> Inferred<Extracted> {
        let shape = self.json_shape(base, scope)?;
        let keys: Option<Vec<String>> = keys
            .iter()
            .map(|key| string_literal(key).map(str::to_string))
            .collect();
        Ok(keys.map_or(Extracted::UNKNOWN, |keys| follow(&shape, &keys)))
    }

    fn row_guards(&self, cond: &Expr, scope: &Scope) -> Vec<String> {
        match cond {
            Expr::Nested(inner) => self.row_guards(inner, scope),
            Expr::BinaryOp {
                left,
                op: BinaryOperator::And,
                right,
            } => {
                let mut found = self.row_guards(left, scope);
                found.extend(self.row_guards(right, scope));
                found
            }
            Expr::IsNotNull(inner) => {
                let reference = match inner.as_ref() {
                    Expr::Identifier(ident) if self.whole_row(inner, scope).is_some() => {
                        ident.value.to_lowercase()
                    }
                    Expr::QualifiedWildcard(name, _) => object_name(name).to_lowercase(),
                    _ => return Vec::new(),
                };
                if scope.reads(&reference) {
                    vec![reference]
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        }
    }

    fn json_operand(&self, expr: &Expr, scope: &Scope) -> Inferred<JsonShape> {
        match expr {
            Expr::Value(_) => Ok(string_literal(expr)
                .and_then(JsonShape::of_literal)
                .unwrap_or(JsonShape::Any)),
            _ => self.json_shape(expr, scope),
        }
    }

    fn json_function(&self, name: &str, args: &[&Expr], scope: &Scope) -> Inferred<JsonShape> {
        Ok(match (name, args) {
            ("JSON_BUILD_OBJECT" | "JSONB_BUILD_OBJECT", _) => self.build_object(args, scope)?,
            ("JSON_OBJECT", _) if matches!(self.dialect, SqlDialect::MySql(_)) => {
                self.build_object(args, scope)?
            }
            ("JSON_ARRAYAGG", [arg]) if matches!(self.dialect, SqlDialect::MySql(_)) => {
                JsonShape::Array(Box::new(self.json_value(arg, scope)?))
            }
            ("JSON_OBJECTAGG", [_, value]) if matches!(self.dialect, SqlDialect::MySql(_)) => {
                JsonShape::Map(Box::new(self.json_value(value, scope)?))
            }
            ("JSON_BUILD_ARRAY" | "JSONB_BUILD_ARRAY" | "JSON_ARRAY", _)
                if name != "JSON_ARRAY" || matches!(self.dialect, SqlDialect::MySql(_)) =>
            {
                let mut element: Option<JsonValue> = None;
                for arg in args {
                    let value = self.json_value(arg, scope)?;
                    element = Some(match element {
                        Some(seen) => JsonValue::unify(&seen, &value),
                        None => value,
                    });
                }
                let element = element.unwrap_or_else(|| JsonValue::new(JsonShape::Never, false));
                JsonShape::Array(Box::new(element))
            }
            ("JSON_AGG" | "JSONB_AGG", [arg]) => {
                JsonShape::Array(Box::new(self.json_value(arg, scope)?))
            }
            (
                "JSON_OBJECT_AGG"
                | "JSONB_OBJECT_AGG"
                | "JSON_OBJECT_AGG_STRICT"
                | "JSONB_OBJECT_AGG_STRICT"
                | "JSON_OBJECT_AGG_UNIQUE"
                | "JSONB_OBJECT_AGG_UNIQUE"
                | "JSON_OBJECT_AGG_UNIQUE_STRICT"
                | "JSONB_OBJECT_AGG_UNIQUE_STRICT",
                [_, value],
            ) => JsonShape::Map(Box::new(self.json_value(value, scope)?)),
            ("TO_JSON" | "TO_JSONB", [arg]) => self.json_value(arg, scope)?.shape,
            ("ROW_TO_JSON", [arg]) => self
                .whole_row(arg, scope)
                .map_or(JsonShape::Any, |(_, row)| row.shape),
            ("COALESCE", _) => {
                let mut shapes = Vec::new();
                for arg in args.iter().filter(|arg| !is_null_literal(arg)) {
                    shapes.push(self.json_operand(arg, scope)?);
                }
                unify_all(shapes)
            }
            ("NULLIF", [first, _]) => self.json_operand(first, scope)?,
            ("JSONB_EXTRACT_PATH" | "JSON_EXTRACT_PATH", [base, keys @ ..]) => {
                self.extract_path(base, keys, scope)?.shape
            }
            _ => JsonShape::Any,
        })
    }

    fn build_object(&self, args: &[&Expr], scope: &Scope) -> Inferred<JsonShape> {
        if !args.len().is_multiple_of(2) {
            return Ok(JsonShape::Any);
        }
        let mut fields: Vec<JsonField> = Vec::new();
        let mut values: Vec<JsonValue> = Vec::new();
        let mut literal_keys = true;
        for pair in args.as_chunks::<2>().0 {
            let value = self.json_value(pair[1], scope)?;
            match string_literal(pair[0]) {
                Some(key) => {
                    fields.retain(|field| field.name != key);
                    fields.push(JsonField {
                        name: key.to_string(),
                        value: value.clone(),
                        optional: false,
                    });
                }
                None => literal_keys = false,
            }
            values.push(value);
        }
        let map = values
            .into_iter()
            .reduce(|a, b| JsonValue::unify(&a, &b))
            .filter(|_| !literal_keys);
        Ok(map.map_or(JsonShape::Object(fields), |value| {
            JsonShape::Map(Box::new(value))
        }))
    }

    fn json_value(&self, expr: &Expr, scope: &Scope) -> Inferred<JsonValue> {
        if let Some((reference, row)) = self.whole_row(expr, scope) {
            return Ok(JsonValue::new(
                row.shape,
                row.nullable || self.facts.is_null_extended(&reference),
            ));
        }
        let nullable = self.nullability(expr, scope, &self.facts).row == Nullability::Nullable
            || self
                .json_extract(expr, scope)
                .is_some_and(|value| value.null);
        let typed = match crate::values::constant(expr) {
            Some(_) => strip(self.expr(expr, scope)?),
            None => self.expr(expr, scope)?,
        };
        let shape = if is_json(&typed) {
            self.json_shape(expr, scope)?
        } else {
            self.shape_of_type(&typed, 0)
        };
        let shape = match (self.dialect, &shape, expr) {
            (SqlDialect::MySql(_), JsonShape::Boolean, Expr::Value(_)) => shape,
            (
                SqlDialect::MySql(_),
                JsonShape::Boolean,
                Expr::Identifier(_) | Expr::CompoundIdentifier(_),
            ) => JsonShape::Integer,
            (SqlDialect::MySql(_), JsonShape::Boolean, _) => JsonShape::Any,
            _ => shape,
        };
        Ok(JsonValue::new(shape, nullable))
    }

    fn whole_row(&self, expr: &Expr, scope: &Scope) -> Option<(String, JsonValue)> {
        let reference = match expr {
            Expr::Identifier(ident) if self.locate_column(expr, scope).is_none() => {
                ident.value.to_lowercase()
            }
            Expr::QualifiedWildcard(name, _) => match name.0.as_slice() {
                [part] => part.as_ident()?.value.to_lowercase(),
                _ => return None,
            },
            _ => return None,
        };
        if !scope.reads(&reference) {
            return None;
        }
        let columns = self.star_columns(Some(&reference), scope)?;
        if columns.iter().any(Column::is_unknown_star) {
            return None;
        }
        let fields = columns
            .iter()
            .map(|col| JsonField {
                name: col.name.clone(),
                value: JsonValue::new(self.column_shape_of(col), col.nullable()),
                optional: false,
            })
            .collect();
        Some((reference, JsonValue::new(JsonShape::Object(fields), false)))
    }

    fn column_shape(&self, expr: &Expr, scope: &Scope) -> JsonShape {
        let found = self.resolve_reference(expr, scope).map(|found| found.found);
        let shape = match found {
            Some(ColumnRef::Virtual { column, .. }) => column.json.clone(),
            _ => None,
        };
        shape.unwrap_or(JsonShape::Any)
    }

    fn column_shape_of(&self, col: &Column) -> JsonShape {
        match (&col.json, col.sql_type.as_deref().map(type_base)) {
            (Some(shape), _) => shape.clone(),
            (None, Some("JSON" | "JSONB")) => JsonShape::Any,
            _ => self.shape_of_type(&col.typed(self.dialect), 0),
        }
    }

    fn shape_of_type(&self, typed: &Typed, depth: usize) -> JsonShape {
        if depth > MAX_DEPTH {
            return JsonShape::Any;
        }
        if let Some(sql_type) = typed.sql() {
            if array_element(sql_type).is_some() {
                let elem = self.element_typed(Some(sql_type));
                let value = JsonValue::new(self.shape_of_type(&elem, depth + 1), false);
                return JsonShape::Array(Box::new(value));
            }
            if let Some(fields) = self.schema.composite(&sql_type.to_lowercase()) {
                return JsonShape::Object(
                    fields
                        .iter()
                        .map(|field| JsonField {
                            name: field.name.clone(),
                            value: JsonValue::new(
                                self.shape_of_type(&field.typed(self.dialect), depth + 1),
                                !field.not_null,
                            ),
                            optional: false,
                        })
                        .collect(),
                );
            }
        }
        let labels = typed
            .values
            .iter()
            .filter(|_| typed.sql().is_some())
            .flat_map(|values| {
                values.iter().map(|value| match value {
                    crate::values::Value::Str(text) => JsonShape::Strings(vec![text.clone()]),
                    crate::values::Value::Int(number) => JsonShape::Integers(vec![*number]),
                })
            });
        if let Some(shape) = labels.reduce(|all, label| all.unify(&label)) {
            return shape;
        }
        match typed.kind() {
            None => match &typed.host {
                Host::Declared(python) if !is_container(python) => JsonShape::String,
                _ => JsonShape::Any,
            },
            Some(Kind::Any | Kind::Hstore | Kind::Record) => JsonShape::Any,
            Some(Kind::Boolean) => JsonShape::Boolean,
            Some(Kind::Integer) => JsonShape::Integer,
            Some(Kind::Float | Kind::Decimal) => JsonShape::Number,
            Some(_) => JsonShape::String,
        }
    }
}

fn is_container(python_type: &str) -> bool {
    ["list[", "dict[", "tuple[", "set["]
        .iter()
        .any(|prefix| python_type.starts_with(prefix))
}

fn is_json(typed: &Typed) -> bool {
    matches!(typed.name(), Some(TypeName::Json | TypeName::Jsonb))
}
