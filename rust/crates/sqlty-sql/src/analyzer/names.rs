use std::borrow::Cow;

use sqlparser::ast::TrimWhereField;
use sqlparser::ast::{
    AccessExpr, DataType, Expr, FunctionArg, Ident, ObjectName, Query, SelectItem, TableAlias,
    TableFactor,
};

use crate::catalog::folded;

use super::ast::leftmost_select;
use super::dialect::SqlDialect;
use super::text_names::ident_name;
use crate::column::Column;

pub(super) fn object_name(name: &ObjectName) -> String {
    name.0
        .last()
        .and_then(|part| part.as_ident())
        .map(|ident| ident.value.to_lowercase())
        .unwrap_or_default()
}

pub(super) fn table_key(name: &ObjectName, dialect: SqlDialect) -> Cow<'_, str> {
    let idents = || name.0.iter().filter_map(|part| part.as_ident());
    let skip = idents().count().saturating_sub(2);
    let mut parts = idents().skip(skip);
    match (parts.next(), parts.next()) {
        (Some(name), None) => folded(name, dialect),
        (schema, name) => {
            let mut key = String::new();
            for (at, ident) in schema.into_iter().chain(name).enumerate() {
                if at > 0 {
                    key.push('.');
                }
                key.push_str(&folded(ident, dialect));
            }
            Cow::Owned(key)
        }
    }
}

pub(super) fn alias_name(ident: &Ident, dialect: SqlDialect) -> String {
    if matches!(dialect, SqlDialect::Postgres(_)) {
        ident_name(ident)
    } else {
        ident.value.clone()
    }
}

pub(super) fn column_name(expr: &Expr) -> String {
    let name = figure_name(expr);
    if name.is_empty() {
        "?column?".to_string()
    } else {
        name
    }
}

pub(super) fn figure_name(expr: &Expr) -> String {
    name_strength(expr).0
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Strength {
    None,
    Weak,
    Named,
}

fn name_strength(expr: &Expr) -> (String, Strength) {
    let named = |name: &str| (name.to_string(), Strength::Named);
    let own = |name: String| {
        let strength = if name.is_empty() {
            Strength::None
        } else {
            Strength::Named
        };
        (name, strength)
    };
    match expr {
        Expr::Identifier(ident) => own(ident_name(ident)),
        Expr::CompoundIdentifier(parts) => own(parts.last().map(ident_name).unwrap_or_default()),
        Expr::Cast {
            expr, data_type, ..
        } => match name_strength(expr) {
            (name, Strength::Named) => (name, Strength::Named),
            _ => (type_column_name(data_type), Strength::Weak),
        },
        Expr::Nested(expr) | Expr::Collate { expr, .. } => name_strength(expr),
        Expr::CompoundFieldAccess { root, access_chain } => access_chain
            .iter()
            .rev()
            .find_map(|access| match access {
                AccessExpr::Dot(Expr::Identifier(field)) => Some(own(ident_name(field))),
                _ => None,
            })
            .unwrap_or_else(|| name_strength(root)),
        Expr::Function(func) => own(func
            .name
            .0
            .last()
            .and_then(|part| part.as_ident())
            .map(ident_name)
            .unwrap_or_default()),
        Expr::Extract { .. } => named("extract"),
        Expr::Case { else_result, .. } => match else_result.as_deref().map(name_strength) {
            Some((name, Strength::Named)) => (name, Strength::Named),
            _ => ("case".to_string(), Strength::Weak),
        },
        Expr::Exists { .. } => named("exists"),
        Expr::Array(_) => named("array"),
        Expr::Tuple(_) => named("row"),
        Expr::Ceil { .. } => named("ceil"),
        Expr::Floor { .. } => named("floor"),
        Expr::Trim { trim_where, .. } => named(match trim_where {
            Some(TrimWhereField::Leading) => "ltrim",
            Some(TrimWhereField::Trailing) => "rtrim",
            _ => "btrim",
        }),
        Expr::Substring {
            shorthand: true, ..
        } => named("substr"),
        Expr::Substring { .. } => named("substring"),
        Expr::IsNormalized { negated: false, .. } => named("is_normalized"),
        Expr::Position { .. } => named("position"),
        Expr::Overlay { .. } => named("overlay"),
        Expr::AtTimeZone { .. } => named("timezone"),
        Expr::Interval(_) => ("interval".to_string(), Strength::Weak),
        Expr::TypedString(typed) => (type_column_name(&typed.data_type), Strength::Weak),
        Expr::Subquery(query) => scalar_subquery_name(query),
        _ => (String::new(), Strength::None),
    }
}

pub(crate) fn type_column_name(data_type: &DataType) -> String {
    let text = data_type.to_string().to_lowercase();
    let base = text.split(['(', '[']).next().unwrap_or_default().trim();
    let zoned = text.contains("with time zone");
    match base {
        "int" | "integer" => "int4",
        "bigint" => "int8",
        "smallint" => "int2",
        "boolean" => "bool",
        "real" => "float4",
        "double precision" | "double" => "float8",
        "character varying" => "varchar",
        "character" | "char" => "bpchar",
        "bit varying" => "varbit",
        "dec" | "decimal" => "numeric",
        "float" => match text
            .split(['(', ')'])
            .nth(1)
            .and_then(|p| p.trim().parse().ok())
        {
            Some(1..=24) => "float4",
            _ => "float8",
        },
        "timestamp" | "timestamp without time zone" if zoned => "timestamptz",
        "timestamp" | "timestamp without time zone" => "timestamp",
        "timestamp with time zone" => "timestamptz",
        "time" | "time without time zone" if zoned => "timetz",
        "time without time zone" => "time",
        "time with time zone" => "timetz",
        other => other.rsplit('.').next().unwrap_or(other),
    }
    .to_string()
}

fn scalar_subquery_name(query: &Query) -> (String, Strength) {
    match leftmost_select(&query.body).and_then(|select| select.projection.first()) {
        Some(SelectItem::UnnamedExpr(expr)) => name_strength(expr),
        Some(SelectItem::ExprWithAlias { alias, .. }) => (alias.value.clone(), Strength::Named),
        _ => (String::new(), Strength::None),
    }
}

pub(super) fn split_access<'e>(
    root: &'e Expr,
    chain: &'e [AccessExpr],
) -> (Cow<'e, Expr>, &'e [AccessExpr]) {
    match (root, chain) {
        (Expr::Identifier(table), [AccessExpr::Dot(Expr::Identifier(column)), rest @ ..]) => (
            Cow::Owned(Expr::CompoundIdentifier(vec![
                table.clone(),
                column.clone(),
            ])),
            rest,
        ),
        _ => (Cow::Borrowed(root), chain),
    }
}

pub(super) fn rename_columns(columns: &mut [Column], alias: &TableAlias, dialect: SqlDialect) {
    for (column, name) in columns.iter_mut().zip(&alias.columns) {
        column.name = alias_name(&name.name, dialect);
    }
}

pub(super) fn called(factor: &TableFactor) -> Option<(&ObjectName, &[FunctionArg])> {
    match factor {
        TableFactor::Table { name, args, .. } => Some((name, &args.as_ref()?.args)),
        TableFactor::Function { name, args, .. } => Some((name, args)),
        _ => None,
    }
}
