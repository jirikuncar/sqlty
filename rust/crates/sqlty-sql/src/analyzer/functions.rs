use sqlparser::ast::{
    BinaryOperator, Expr, FunctionArg, FunctionArgExpr, FunctionArgOperator, FunctionArguments,
    Value,
};

use super::branches::Branches;
use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::expr::{from_sql_type, range_element, range_kind};
use super::inference::{
    aggregate, function_rules, numeric_rank, FunctionRule, Operand, Returns, TypeName,
};
use super::sources::{resolve, Scope};
use super::type_algebra::{
    common_of, compared, mysql_date_add, mysql_date_shift, operand_type, rule_operand, strip,
};
use super::typed::Typed;
use super::Inferred;

use Returns::{Arg, Elem};

pub(super) type RuleArguments = [Option<Typed>; 2];

pub(super) fn function_name(func: &sqlparser::ast::Function) -> String {
    func.name
        .0
        .last()
        .and_then(|part| part.as_ident())
        .map(|ident| ident.value.to_uppercase())
        .unwrap_or_default()
}

pub(super) fn arg_list(args: &FunctionArguments) -> &[FunctionArg] {
    match args {
        FunctionArguments::List(list) => &list.args,
        _ => &[],
    }
}

pub(super) fn positional_args(args: &FunctionArguments) -> Vec<&Expr> {
    match args {
        FunctionArguments::List(list) => list
            .args
            .iter()
            .map_while(|arg| match arg {
                FunctionArg::Unnamed(FunctionArgExpr::Expr(Expr::Named { expr, .. })) => {
                    Some(&**expr)
                }
                FunctionArg::Unnamed(FunctionArgExpr::Expr(expr))
                | FunctionArg::Named {
                    arg: FunctionArgExpr::Expr(expr),
                    operator: FunctionArgOperator::Space,
                    ..
                } => Some(expr),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

impl<'a> Analyzer<'a> {
    pub(super) fn function_type(
        &self,
        returns: Returns,
        args: &[&Expr],
        scope: &Scope,
    ) -> Inferred<Typed> {
        self.function_type_of(returns, args, &[None, None], scope)
    }

    pub(super) fn function_type_of(
        &self,
        returns: Returns,
        args: &[&Expr],
        known: &RuleArguments,
        scope: &Scope,
    ) -> Inferred<Typed> {
        let arg = |i: usize| match (known.get(i), args.get(i)) {
            (Some(Some(typed)), _) => Ok(typed.clone()),
            (_, Some(arg)) => self.expr(arg, scope),
            (_, None) => Ok(Typed::UNKNOWN),
        };
        let sql = |name: &str| Ok(from_sql_type(name, self.dialect));
        match returns {
            Returns::Void => Ok(from_sql_type("VOID", self.dialect).shown_as("None")),
            Arg(i) => Ok(strip(arg(i)?)),
            Returns::Same(i) if args.len() >= 3 => {
                let value = strip(arg(i)?);
                let default = arg(args.len() - 1)?;
                Ok(common_of([value.clone(), default], self.dialect).unwrap_or(value))
            }
            Returns::Same(i) => Ok(Some(arg(i)?)
                .filter(|typed| !typed.is_null())
                .unwrap_or(Typed::UNKNOWN)),
            Returns::Compared => Ok(compared(arg(0)?, &arg(1)?, self.dialect)),
            Returns::Common => {
                let args = [strip(arg(0)?), strip(arg(1)?)];
                Ok(common_of(args, self.dialect)
                    .filter(|typed| {
                        matches!(operand_type(typed).and_then(numeric_rank), Some(0..=3))
                    })
                    .unwrap_or(Typed::UNKNOWN))
            }
            Returns::FirstKnown => {
                let mut typed_args = Vec::with_capacity(args.len());
                for expr in args {
                    typed_args.push(self.expr(expr, scope)?);
                }
                Ok(self.unified("argument", &typed_args))
            }
            Returns::Branches(guard) => {
                self.branches_typed("argument", &Branches::of_call(guard, args), scope)
            }
            Returns::StrToDate(i) => Ok(self.named_by(args.get(i), str_to_date_type)),
            Returns::DatePart(i) => Ok(self.named_by(args.get(i), date_part_type)),
            Returns::Sequence(i) => {
                Ok(args.get(i).map_or(Typed::UNKNOWN, |arg| self.sequence(arg)))
            }
            Elem(i) => Ok(self.unnested_typed(arg(i)?.sql())),
            Returns::ArrayOf(i) => {
                let typed = arg(i)?;
                Ok(typed
                    .sql()
                    .map_or(Typed::UNKNOWN, |elem| self.array_of(elem)))
            }
            Returns::Range(i) | Returns::Multirange(i) => {
                let typed = arg(i)?;
                let suffix = match returns {
                    Returns::Range(_) => "RANGE",
                    _ => "MULTIRANGE",
                };
                match typed.sql().filter(|ty| range_element(ty).is_some()) {
                    Some(ty) => sql(&format!("{}{suffix}", range_kind(ty).unwrap_or_default())),
                    None => Ok(Typed::UNKNOWN),
                }
            }
            Returns::Bound => {
                let typed = arg(0)?;
                match typed.sql().and_then(range_element) {
                    Some(elem) => sql(elem),
                    None if typed.is_known() => sql("TEXT"),
                    None => Ok(Typed::UNKNOWN),
                }
            }
            Returns::Mean => {
                let typed = arg(0)?;
                match operand_type(&typed) {
                    Some(TypeName::Double | TypeName::Float) => sql("DOUBLE"),
                    Some(TypeName::Interval) => sql("INTERVAL"),
                    Some(_) => sql("DECIMAL"),
                    None => Ok(Typed::UNKNOWN),
                }
            }
            Returns::Real | Returns::Scaled => {
                let typed = arg(0)?;
                match operand_type(&typed) {
                    _ if matches!(returns, Returns::Scaled) && args.len() > 1 => sql("DECIMAL"),
                    Some(TypeName::Double | TypeName::Float) => sql("DOUBLE"),
                    Some(ty) if numeric_rank(ty).is_some_and(|rank| rank <= 2) => sql("DOUBLE"),
                    Some(TypeName::Decimal | TypeName::Numeric) => sql("DECIMAL"),
                    _ => Ok(Typed::UNKNOWN),
                }
            }
            Returns::DateAdd => {
                let date = arg(0)?;
                Ok(match args.get(1) {
                    Some(interval @ Expr::Interval(_)) => mysql_date_add(
                        &BinaryOperator::Plus,
                        (args[0], &date),
                        (interval, &Typed::UNKNOWN),
                    )
                    .map_or(Typed::UNKNOWN, |ty| from_sql_type(ty, self.dialect)),
                    Some(_) => mysql_date_shift(&date, true, false)
                        .map_or(Typed::UNKNOWN, |ty| from_sql_type(ty, self.dialect)),
                    None => Typed::UNKNOWN,
                })
            }
            Returns::TimestampAdd => {
                let unit_in = |units: &[&str]| {
                    matches!(
                        args.first(),
                        Some(Expr::Identifier(unit))
                            if units.iter().any(|known| unit.value.eq_ignore_ascii_case(known))
                    )
                };
                let whole_days = unit_in(&["DAY", "WEEK", "MONTH", "QUARTER", "YEAR"]);
                let time_only = unit_in(&["HOUR", "MINUTE", "SECOND", "MICROSECOND"]);
                Ok(mysql_date_shift(&arg(2)?, whole_days, time_only)
                    .map_or(Typed::UNKNOWN, |ty| from_sql_type(ty, self.dialect)))
            }
            Returns::Integral => {
                let typed = arg(0)?;
                let sql_type = typed.sql().unwrap_or_default();
                match operand_type(&typed) {
                    Some(TypeName::Double | TypeName::Float | TypeName::Real) => sql("DOUBLE"),
                    Some(ty)
                        if matches!(ty, TypeName::Decimal | TypeName::Numeric)
                            && decimal_integer_digits(sql_type) > 18 =>
                    {
                        Ok(strip(typed))
                    }
                    Some(_) => sql("BIGINT"),
                    None => Ok(Typed::UNKNOWN),
                }
            }
            Returns::Trunc(i) => {
                let typed = arg(i)?;
                match operand_type(&typed) {
                    Some(TypeName::Date) => sql("TIMESTAMPTZ"),
                    Some(TypeName::Timestamp | TypeName::Timestamptz | TypeName::Interval) => {
                        Ok(typed)
                    }
                    _ => Ok(Typed::UNKNOWN),
                }
            }
            Returns::Text(i) => {
                let typed = arg(i)?;
                match operand_type(&typed) {
                    Some(
                        bytes @ (TypeName::Varbinary
                        | TypeName::Binary
                        | TypeName::Bytea
                        | TypeName::Blob),
                    ) => sql(bytes.text().unwrap_or_default()),
                    Some(bits @ (TypeName::Bit | TypeName::Varbit))
                        if matches!(self.dialect, SqlDialect::Postgres(_)) =>
                    {
                        sql(bits.text().unwrap_or_default())
                    }
                    Some(TypeName::Bit) if matches!(self.dialect, SqlDialect::MySql(_)) => {
                        sql("VARBINARY")
                    }
                    _ => sql("TEXT"),
                }
            }
            Returns::Random if args.is_empty() => sql("DOUBLE"),
            Returns::Random | Returns::Series => {
                let bounds = [arg(0)?, arg(1)?];
                let common = common_of(bounds, self.dialect);
                match (returns, common.as_ref().and_then(operand_type)) {
                    (_, Some(TypeName::Smallint | TypeName::Int)) => sql("INT"),
                    (_, Some(TypeName::Bigint)) => sql("BIGINT"),
                    (_, Some(TypeName::Decimal | TypeName::Numeric)) => sql("DECIMAL"),
                    (_, Some(TypeName::Timestamp)) => sql("TIMESTAMP"),
                    (Returns::Random, Some(TypeName::Date)) => sql("DATE"),
                    (_, Some(TypeName::Timestamptz | TypeName::Date)) => sql("TIMESTAMPTZ"),
                    _ => Ok(Typed::UNKNOWN),
                }
            }
        }
    }

    pub(super) fn function_rule(
        &self,
        name: &str,
        args: &[&Expr],
        scope: &Scope,
    ) -> Inferred<Option<(&'static FunctionRule, RuleArguments)>> {
        let rules = function_rules(name);
        if rules.is_empty() || self.unreleased(name) || self.missing(name) {
            return Ok(None);
        }
        self.applied_rule(rules, args, scope)
    }

    pub(super) fn applied_rule(
        &self,
        rules: &'static [FunctionRule],
        args: &[&Expr],
        scope: &Scope,
    ) -> Inferred<Option<(&'static FunctionRule, RuleArguments)>> {
        let server = self.schema.server();
        let available = || {
            let held = |rule: &&FunctionRule| rule.available(self.dialect, server);
            rules.iter().filter(held)
        };
        let typed = |position: usize| -> Inferred<Option<Typed>> {
            if !available().any(|rule| rule.reads(position)) {
                return Ok(None);
            }
            Ok(Some(match args.get(position) {
                Some(arg) => self.expr(arg, scope)?,
                None => Typed::UNKNOWN,
            }))
        };
        let typed = [typed(0)?, typed(1)?];
        let [first, second] = [0, 1].map(|at| {
            let typed = { &typed }.get(at)?.as_ref()?;
            rule_argument(args.get(at).copied(), typed)
        });
        let mut all = Vec::new();
        if available().any(FunctionRule::reads_all) {
            for arg in args {
                all.push(rule_operand(&self.expr(arg, scope)?));
            }
        }
        let found = available().find(|rule| rule.applies(first, second, &all));
        Ok(found.map(|rule| (rule, typed.clone())))
    }

    fn named_by(&self, arg: Option<&&Expr>, sql_type: fn(&str) -> &'static str) -> Typed {
        match arg {
            Some(Expr::Value(value)) => match value.value.clone().into_string() {
                Some(text) => from_sql_type(sql_type(&text), self.dialect),
                None => Typed::UNKNOWN,
            },
            _ => Typed::UNKNOWN,
        }
    }

    pub(super) fn sum(&self, typed: Typed, arg: Option<&Expr>, scope: &Scope) -> Inferred<Typed> {
        let typed = strip(typed);
        if typed.is_known() {
            return Ok(typed);
        }
        let numeric = from_sql_type("NUMERIC", self.dialect);
        let table = match arg {
            _ if scope.is_empty() => return Ok(numeric),
            Some(Expr::Identifier(_)) => scope[0].table.clone(),
            Some(Expr::CompoundIdentifier(parts)) if parts.len() >= 2 => {
                resolve(&parts[parts.len() - 2].value, scope)
            }
            _ => return Ok(numeric),
        };
        let missing = table.named().is_some_and(|table| {
            self.schema.table(table).is_some() && self.virtual_columns(table).is_none()
        });
        Ok(if missing { Typed::default() } else { numeric })
    }
}

fn str_to_date_type(format: &str) -> &'static str {
    let specifiers: Vec<char> = format
        .split('%')
        .skip(1)
        .filter_map(|part| part.chars().next())
        .collect();
    let time = specifiers.iter().any(|c| "fHhIiklprSsT".contains(*c));
    let date = specifiers
        .iter()
        .any(|c| "abcDdeJjMmUuVvWwXxYy".contains(*c));
    match (date, time) {
        (true, true) => "DATETIME",
        (false, true) => "TIME",
        _ => "DATE",
    }
}

pub(super) fn rule_argument(arg: Option<&Expr>, typed: &Typed) -> Option<Operand> {
    let Some(arg) = arg else {
        return Some(Operand::ABSENT);
    };
    let named = rule_operand(typed);
    match is_untyped(arg) {
        true => Some(Operand::untyped(named)),
        false => named,
    }
}

pub(super) fn is_untyped(expr: &Expr) -> bool {
    match expr {
        Expr::Nested(inner) => is_untyped(inner),
        Expr::Value(value) => {
            matches!(
                value.value,
                Value::SingleQuotedString(_) | Value::Null | Value::Placeholder(_)
            )
        }
        _ => false,
    }
}

fn date_part_type(part: &str) -> &'static str {
    if part.eq_ignore_ascii_case("epoch") || part.eq_ignore_ascii_case("julian") {
        "DOUBLE"
    } else {
        "BIGINT"
    }
}

fn decimal_integer_digits(sql_type: &str) -> u32 {
    let numbers: Vec<u32> = sql_type
        .split(['(', ',', ')'])
        .filter_map(|part| part.trim().parse().ok())
        .collect();
    match numbers.as_slice() {
        [precision, scale, ..] => precision.saturating_sub(*scale),
        [precision] => *precision,
        [] => 10,
    }
}

pub(crate) fn is_aggregate_call(expr: &Expr, dialect: SqlDialect) -> bool {
    let Expr::Function(func) = expr else {
        return false;
    };
    if func.over.is_some() {
        return false;
    }
    let name = function_name(func);
    aggregate(&name, dialect).is_some()
        && !is_scalar_min_max(&name, positional_args(&func.args).len(), dialect)
}

pub(super) fn is_scalar_min_max(name: &str, args: usize, dialect: SqlDialect) -> bool {
    matches!(name, "MIN" | "MAX") && args >= 2 && dialect != SqlDialect::Other("duckdb")
}
