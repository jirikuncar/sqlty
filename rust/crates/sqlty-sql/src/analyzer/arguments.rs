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
