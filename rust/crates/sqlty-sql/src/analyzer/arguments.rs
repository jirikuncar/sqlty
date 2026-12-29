use std::fmt::Write;
use std::ops::ControlFlow;

use sqlparser::ast::{
    visit_expressions, Expr, Function, FunctionArg, FunctionArgExpr, FunctionArguments, Spanned,
    Statement,
};
use sqlparser::tokenizer::{Span, Token, Tokenizer};

use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::names::table_key;
use super::sql_type::type_base;
use super::type_algebra::numeric_rank;
use super::typed::Typed;
use crate::diagnostics::Rule;
use crate::signatures::{signatures, Signature};

impl Analyzer<'_> {
    pub(super) fn check_argument_counts(&self, stmt: &Statement, text: &str) {
        if !text.contains('(') {
            return;
        }
        let _ = visit_expressions(stmt, |expr| {
            match expr {
                Expr::Function(func) => self.check_arguments(func),
                Expr::Substring {
                    expr,
                    substring_from: None,
                    substring_for: None,
                    shorthand,
                    ..
                } => self.check_substring(*shorthand, expr.span(), text),
                _ => {}
            }
            ControlFlow::<()>::Continue(())
        });
    }

    pub(super) fn check_arguments(&self, func: &Function) {
        let FunctionArguments::List(list) = &func.args else {
            return;
        };
        let name = self.builtin_name(&func.name);
        let overloads = signatures(self.dialect, &name);
        if overloads.is_empty()
            || name == "COUNT"
            || !func.within_group.is_empty()
            || list
                .args
                .iter()
                .any(|arg| !matches!(arg, FunctionArg::Unnamed(_)))
            || self
                .schema
                .defines_function(&table_key(&func.name, self.dialect))
        {
            return;
        }
        let star = |arg: &FunctionArg| match arg {
            FunctionArg::Unnamed(FunctionArgExpr::Wildcard) => Some(true),
            FunctionArg::Unnamed(FunctionArgExpr::QualifiedWildcard(_)) => Some(false),
            _ => None,
        };
        if self.dialect == SqlDialect::Other("duckdb")
            && list.args.iter().any(|a| star(a).is_some())
        {
            return;
        }
        let star = list.args.iter().any(|arg| star(arg) == Some(true));
        self.check_count(overloads, list.args.len(), star, func.name.span());
    }

    pub(super) fn check_argument_types(&self, func: &Function, args: &[Typed]) {
        let name = self.builtin_name(&func.name);
        let overloads = signatures(self.dialect, &name);
        let kinds: Vec<Option<Kind>> = args.iter().map(argument_kind).collect();
        if kinds.iter().all(Option::is_none) {
            return;
        }
        let counted: Vec<&Signature> = overloads
            .iter()
            .filter(|s| s.accepts(kinds.len()))
            .collect();
        if !matches!(self.dialect, SqlDialect::Postgres(_))
            || counted.is_empty()
            || name == "COUNT"
            || !func.within_group.is_empty()
            || !matches!(&func.args, FunctionArguments::List(list) if list.args.iter().all(
                |arg| matches!(arg, FunctionArg::Unnamed(FunctionArgExpr::Expr(_)))
            ))
            || self
                .schema
                .defines_function(&table_key(&func.name, self.dialect))
            || counted.iter().any(|s| takes_kinds(s, &kinds))
        {
            return;
        }
        let written: Vec<&str> = args
            .iter()
            .map(|arg| arg.sql().unwrap_or("unknown"))
            .collect();
        let message = format!(
            "no {} `{}` takes ({})",
            self.dialect.database(),
            counted[0].name,
            written.join(", ")
        );
        let _at = self.diag.at(func.name.span());
        self.diag.record(Rule::RejectedQuery, message);
    }

    fn check_substring(&self, shorthand: bool, argument: Span, text: &str) {
        let written = if shorthand { "substr" } else { "substring" };
        if self.schema.defines_function(written) {
            return;
        }
        let named = |name: &str| Some(signatures(self.dialect, name)).filter(|o| !o.is_empty());
        let overloads = match shorthand {
            true => named("SUBSTR"),
            false => named("SUBSTRING").or_else(|| named("SUBSTR")),
        };
        if let Some(overloads) = overloads.filter(|o| !o.iter().any(|s| s.accepts(1))) {
            let span = name_before(text, argument, self.dialect).unwrap_or(argument);
            self.check_count(overloads, 1, false, span);
        }
    }

    fn check_count(&self, overloads: &[Signature], count: usize, star: bool, span: Span) {
        if !star && overloads.iter().any(|s| s.accepts(count)) {
            return;
        }
        let name = overloads[0].name;
        let mut message = if star {
            format!("`{name}` takes no `*`, only `count` does")
        } else {
            format!("`{name}` takes {}, got {count}", takes(overloads))
        };
        for (i, overload) in overloads.iter().enumerate() {
            let _ = write!(
                message,
                "{}{}",
                if i == 0 { ": " } else { "; " },
                overload.label
            );
        }
        let _at = self.diag.at(span);
        self.diag.record(Rule::ArgumentCountMismatch, message);
    }
}

fn takes(overloads: &[Signature]) -> String {
    let repeated = overloads
        .iter()
        .filter(|s| s.variadic)
        .map(|s| s.required)
        .min();
    let most = overloads
        .iter()
        .filter(|s| !s.variadic)
        .map(|s| s.parameters.len())
        .max()
        .unwrap_or(0);
    let counts: Vec<usize> = (0..=most)
        .filter(|&n| repeated.is_none_or(|least| n < least))
        .filter(|&n| overloads.iter().any(|s| s.accepts(n)))
        .collect();
    let mut words: Vec<String> = match counts.as_slice() {
        [first, .., last] if counts.len() > 2 && last - first + 1 == counts.len() => {
            vec![format!("{first} to {last}")]
        }
        _ => counts.iter().map(ToString::to_string).collect(),
    };
    words.extend(repeated.map(|least| format!("at least {least}")));
    let plural = if words == ["1"] || words == ["at least 1"] {
        ""
    } else {
        "s"
    };
    let text = match words.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        _ => words.concat(),
    };
    format!("{text} argument{plural}")
}

fn name_before(text: &str, argument: Span, dialect: SqlDialect) -> Option<Span> {
    let tokens = Tokenizer::new(dialect.parser_dialect().as_ref(), text)
        .tokenize_with_location()
        .ok()?;
    let before = |start: sqlparser::tokenizer::Location| {
        (start.line, start.column) < (argument.start.line, argument.start.column)
    };
    let keyword = ["SUBSTR", "SUBSTRING"];
    tokens.iter().rev().find_map(|token| match &token.token {
        Token::Word(word)
            if before(token.span.start)
                && word.quote_style.is_none()
                && keyword.iter().any(|k| word.value.eq_ignore_ascii_case(k)) =>
        {
            Some(token.span)
        }
        _ => None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Number,
    Text,
    Boolean,
    Date,
    Time,
    Interval,
    Json,
    Uuid,
    Bytea,
    Money,
    Array,
}

fn argument_kind(typed: &Typed) -> Option<Kind> {
    let sql = typed.sql()?;
    if sql.starts_with("ARRAY") {
        return Some(Kind::Array);
    }
    let base = type_base(sql);
    Some(match base {
        _ if numeric_rank(base).is_some() => Kind::Number,
        "TEXT" | "VARCHAR" | "CHAR" => Kind::Text,
        "BOOLEAN" => Kind::Boolean,
        "DATE" | "TIMESTAMP" | "TIMESTAMPTZ" => Kind::Date,
        "TIME" | "TIMETZ" => Kind::Time,
        "INTERVAL" => Kind::Interval,
        "JSON" | "JSONB" => Kind::Json,
        "UUID" => Kind::Uuid,
        "VARBINARY" => Kind::Bytea,
        "MONEY" => Kind::Money,
        _ => return None,
    })
}

enum Takes {
    Any,
    Kind(Kind),
    Arrays,
    None,
}

fn parameter_takes(label: &str) -> Takes {
    let written = label
        .rsplit_once(": ")
        .map_or(label, |(_, written)| written);
    match written.trim() {
        array if array.ends_with("[]") => Takes::Arrays,
        "smallint" | "integer" | "bigint" | "numeric" | "real" | "double precision"
        | "numeric_type" => Takes::Kind(Kind::Number),
        "text" | "character varying" | "character" => Takes::Kind(Kind::Text),
        "boolean" => Takes::Kind(Kind::Boolean),
        "date" | "timestamp" | "timestamp with time zone" | "timestamp without time zone" => {
            Takes::Kind(Kind::Date)
        }
        "interval" => Takes::Kind(Kind::Interval),
        "json" | "jsonb" => Takes::Kind(Kind::Json),
        "bytea" => Takes::Kind(Kind::Bytea),
        "money" => Takes::Kind(Kind::Money),
        "anyarray" | "anycompatiblearray" => Takes::Arrays,
        "anyrange"
        | "anymultirange"
        | "anycompatiblerange"
        | "anycompatiblemultirange"
        | "anyenum"
        | "cstring" => Takes::None,
        _ => Takes::Any,
    }
}

fn takes_kinds(signature: &Signature, kinds: &[Option<Kind>]) -> bool {
    kinds.iter().enumerate().all(|(index, &kind)| {
        let label = signature
            .parameter(index)
            .and_then(|at| signature.parameter_label(at));
        let (Some(kind), Some(label)) = (kind, label) else {
            return true;
        };
        match parameter_takes(label) {
            Takes::Any => true,
            Takes::Kind(takes) => takes == kind || (kind, takes) == (Kind::Time, Kind::Interval),
            Takes::Arrays => kind == Kind::Array || signature.variadic,
            Takes::None => false,
        }
    })
}
