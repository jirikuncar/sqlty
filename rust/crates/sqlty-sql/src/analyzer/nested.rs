use sqlparser::ast::{
    DictionaryField, Expr, FunctionArg, FunctionArgExpr, FunctionArguments, Ident,
};

use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::expr::from_sql_type;
use super::functions::arg_list;
use super::inference::{function_rules, FunctionRule, Nested};
use super::json::is_null_literal;
use super::sources::Scope;
use super::sql_type::{array_element, SqlType};
use super::type_algebra::{category, common_of, is_text, strip};
use super::typed::Typed;
use super::Inferred;
use crate::catalog::lowercase;
use crate::values::{self, Value};

pub(super) const DUCKDB: SqlDialect = SqlDialect::Other("duckdb");

const DUCKDB_BARE_CALLS: [&str; 6] = [
    "current_catalog",
    "current_role",
    "current_schema",
    "current_user",
    "session_user",
    "user",
];

impl Analyzer<'_> {
    pub(super) fn nested_type(
        &self,
        nested: Nested,
        args: &[&Expr],
        scope: &Scope,
    ) -> Inferred<Typed> {
        let arg = |i: usize| {
            args.get(i)
                .map_or(Ok(Typed::UNKNOWN), |arg| self.expr(arg, scope))
        };
        Ok(match nested {
            Nested::List(i) => self.decayed(arg(i)?),
            Nested::Item(i) => self.element_typed(arg(i)?.sql()),
            Nested::Lists => self.common_list(args, None, scope)?,
            Nested::ListWith(i) => self.common_list(args, Some(i), scope)?,
            Nested::Elements => self.array_typed(args.iter().copied(), scope)?,
            Nested::Counted(i) if args.len() > i => self.list_of(&arg(0)?),
            Nested::Counted(_) => arg(0)?,
            Nested::Subscript => args.get(1).map_or(Ok(Typed::UNKNOWN), |index| {
                arg(0).map(|container| self.subscripted(&container, index))
            })?,
            Nested::MapKeys(i) => self.map_side(&arg(i)?, |key, _| key),
            Nested::MapValues(i) => self.map_side(&arg(i)?, |_, value| value),
            Nested::Row => {
                let fields = args
                    .iter()
                    .map(|arg| Ok((None::<String>, self.expr(arg, scope)?)));
                self.composed(fields.collect::<Inferred<_>>()?, SqlType::Row)
            }
            Nested::Struct => Typed::UNKNOWN,
        })
    }

    pub(super) fn decayed(&self, typed: Typed) -> Typed {
        match typed.sql().and_then(array_element) {
            Some(element) => self.array_of(element),
            None => strip(typed, self.dialect),
        }
    }

    fn list_of(&self, element: &Typed) -> Typed {
        let sql = element.sql().or_else(|| category(element));
        sql.map_or(Typed::UNKNOWN, |sql| self.array_of(sql))
    }

    fn common_list(
        &self,
        args: &[&Expr],
        element: Option<usize>,
        scope: &Scope,
    ) -> Inferred<Typed> {
        let mut lists = Vec::with_capacity(args.len());
        for (at, arg) in args.iter().enumerate() {
            if is_null_literal(arg) {
                continue;
            }
            let typed = self.expr(arg, scope)?;
            let list = match element == Some(at) {
                true => self.list_of(&typed),
                false => self.decayed(typed),
            };
            if list == Typed::UNKNOWN {
                return Ok(list);
            }
            lists.push(list);
        }
        Ok(common_of(lists, self.dialect).unwrap_or(Typed::UNKNOWN))
    }

    fn map_side(&self, map: &Typed, side: fn(SqlType, SqlType) -> SqlType) -> Typed {
        match map.sql().map(SqlType::parse) {
            Some(SqlType::Map(key, value)) => self.array_of(&side(*key, *value).to_string()),
            _ => Typed::UNKNOWN,
        }
    }

    pub(super) fn subscripted(&self, container: &Typed, index: &Expr) -> Typed {
        if self.dialect != DUCKDB {
            return self.element_typed(container.sql());
        }
        if is_text(container) {
            return from_sql_type("VARCHAR", self.dialect);
        }
        let index = values::constant(index);
        let found = match (container.sql().map(SqlType::parse), &index) {
            (Some(SqlType::Array { element, .. }), _) => element.map(|element| *element),
            (Some(SqlType::Map(_, value)), _) => Some(*value),
            (Some(SqlType::Struct(fields)), Some(Value::Str(name))) => field_named(fields, name),
            (Some(SqlType::Struct(fields)), Some(Value::Int(at))) => numbered(fields, *at),
            (Some(SqlType::Row(fields)), Some(Value::Int(at))) => numbered(fields, *at),
            _ => None,
        };
        found.map_or(Typed::UNKNOWN, |ty| self.named_typed(&ty.to_string()))
    }

    pub(super) fn struct_field(&self, container: &Typed, field: &Ident) -> Typed {
        let found = match container.sql().map(SqlType::parse) {
            Some(SqlType::Struct(fields)) => field_named(fields, &field.value),
            Some(SqlType::Map(_, value)) => Some(*value),
            _ => None,
        };
        found.map_or(Typed::UNKNOWN, |ty| self.named_typed(&ty.to_string()))
    }

    pub(super) fn field_path(&self, parts: &[Ident], scope: &Scope) -> Option<Typed> {
        if self.dialect != DUCKDB {
            return None;
        }
        let (first, _) = parts.split_first()?;
        if scope
            .find(&lowercase(&first.value))
            .is_some_and(|source| !self.reads_columns(source))
        {
            return None;
        }
        (1..parts.len()).rev().find_map(|at| {
            let (column, fields) = parts.split_at_checked(at)?;
            let column = match column {
                [column] => Expr::Identifier(column.clone()),
                qualified => Expr::CompoundIdentifier(qualified.to_vec()),
            };
            let column = self.column_typed(&column, scope)?;
            Some(
                fields
                    .iter()
                    .fold(column, |typed, field| self.struct_field(&typed, field)),
            )
        })
    }

    pub(super) fn dictionary_typed(
        &self,
        fields: &[DictionaryField],
        scope: &Scope,
    ) -> Inferred<Typed> {
        let fields = fields
            .iter()
            .map(|field| Ok((field.key.value.clone(), self.expr(&field.value, scope)?)));
        Ok(self.composed(fields.collect::<Inferred<_>>()?, SqlType::Struct))
    }

    pub(super) fn struct_pack(&self, args: &FunctionArguments, scope: &Scope) -> Inferred<Typed> {
        let mut fields = Vec::new();
        for arg in arg_list(args) {
            let Some((name, value)) = packed(arg) else {
                return Ok(Typed::UNKNOWN);
            };
            fields.push((name.value.clone(), self.expr(value, scope)?));
        }
        Ok(self.composed(fields, SqlType::Struct))
    }

    fn composed<N>(
        &self,
        fields: Vec<(N, Typed)>,
        compose: fn(Vec<(N, SqlType)>) -> SqlType,
    ) -> Typed {
        let typed = |(name, typed): (N, Typed)| {
            let sql = typed.sql().or_else(|| category(&typed))?;
            Some((name, SqlType::parse(sql)))
        };
        match fields.into_iter().map(typed).collect::<Option<_>>() {
            Some(fields) => from_sql_type(&compose(fields).to_string(), self.dialect),
            None => Typed::UNKNOWN,
        }
    }

    pub(super) fn bare_call(&self, ident: &Ident, scope: &Scope) -> Option<&'static FunctionRule> {
        let named = |name: &&str| ident.value.eq_ignore_ascii_case(name);
        let called = match self.dialect {
            _ if ident.quote_style.is_some() => false,
            SqlDialect::MySql(_) => named(&"current_user"),
            DUCKDB => DUCKDB_BARE_CALLS.iter().any(named) && self.lacks_column(ident, scope),
            _ => false,
        };
        if !called {
            return None;
        }
        let server = self.schema.server();
        function_rules(&ident.value.to_uppercase())
            .iter()
            .find(|rule| rule.available(self.dialect, server))
    }
}

fn packed(arg: &FunctionArg) -> Option<(&Ident, &Expr)> {
    match arg {
        FunctionArg::Named {
            name,
            arg: FunctionArgExpr::Expr(value),
            ..
        } => Some((name, value)),
        FunctionArg::Unnamed(FunctionArgExpr::Expr(value)) => match value {
            Expr::Identifier(name) => Some((name, value)),
            Expr::CompoundIdentifier(parts) => Some((parts.last()?, value)),
            _ => None,
        },
        _ => None,
    }
}

fn field_named(fields: Vec<(String, SqlType)>, name: &str) -> Option<SqlType> {
    let mut fields = fields.into_iter();
    fields
        .find(|(field, _)| field.eq_ignore_ascii_case(name))
        .map(|(_, ty)| ty)
}

fn numbered<N>(fields: Vec<(N, SqlType)>, at: i64) -> Option<SqlType> {
    let at = usize::try_from(at).ok()?.checked_sub(1)?;
    fields.into_iter().nth(at).map(|(_, ty)| ty)
}
