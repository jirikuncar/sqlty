use std::sync::LazyLock;

use sqlparser::ast::{Expr, Value};

use super::ast::tests_null;
use super::branches::Branches;
use super::context::Analyzer;
use super::facts::Facts;
use super::functions::RuleArguments;
use super::inference::{
    agreed, function_rules, FunctionNullability, FunctionRule, FunctionType, RuleRef,
};
use super::sources::Scope;
use super::typed::Typed;
use super::Inferred;
use crate::column::{any_nullable, Nulls};

pub(super) struct Syntax<'e> {
    pub(super) rules: &'static [FunctionRule],
    pub(super) args: Vec<&'e Expr>,
}

fn named(expr: &Expr) -> Option<&'static str> {
    Some(match expr {
        Expr::AtTimeZone { .. } => "TIMEZONE",
        Expr::Ceil { .. } => "CEIL",
        Expr::Floor { .. } => "FLOOR",
        Expr::Overlay { .. } => "OVERLAY",
        Expr::Position { .. } => "POSITION",
        Expr::Substring { .. } => "SUBSTRING",
        Expr::Trim { .. } => "TRIM",
        Expr::AllOp { .. } => "AllOp",
        Expr::AnyOp { .. } => "AnyOp",
        Expr::Between { .. } => "Between",
        Expr::Case { .. } => "Case",
        Expr::Exists { .. } => "Exists",
        Expr::Extract { .. } => "Extract",
        Expr::ILike { .. } => "ILike",
        Expr::In { .. } => "In",
        Expr::Interval(_) => "Interval",
        Expr::IsJson { .. } => "IsJson",
        Expr::IsNormalized { .. } => "IsNormalized",
        Expr::Like { .. } => "Like",
        Expr::MatchAgainst { .. } => "MatchAgainst",
        Expr::MemberOf(_) => "MemberOf",
        Expr::Prefixed { .. } => "Prefixed",
        Expr::RLike { .. } => "RLike",
        Expr::SimilarTo { .. } => "SimilarTo",
        Expr::Tuple(_) => "Tuple",
        _ if tests_null(expr) => "Is",
        _ => return None,
    })
}

fn word(expr: &Expr) -> Option<String> {
    let word = match expr {
        Expr::Extract { field, .. } => field.to_string(),
        Expr::Prefixed { prefix, .. } => prefix.value.clone(),
        _ => return None,
    };
    Some(word.trim_matches(['\'', '"']).to_ascii_uppercase())
}

static FIRST: LazyLock<Expr> = LazyLock::new(|| Expr::value(Value::Number("1".to_string(), false)));

fn arguments(expr: &Expr) -> Vec<&Expr> {
    match expr {
        Expr::AtTimeZone {
            timestamp,
            time_zone,
        } => vec![time_zone, timestamp],
        Expr::Ceil { expr, .. }
        | Expr::Floor { expr, .. }
        | Expr::Extract { expr, .. }
        | Expr::IsJson { expr, .. }
        | Expr::IsNormalized { expr, .. }
        | Expr::Prefixed { value: expr, .. } => vec![expr],
        Expr::Overlay {
            expr,
            overlay_what,
            overlay_from,
            overlay_for,
        } => [expr, overlay_what, overlay_from]
            .into_iter()
            .chain(overlay_for)
            .map(|arg| &**arg)
            .collect(),
        Expr::Position { expr, r#in } => vec![expr, r#in],
        Expr::Substring {
            expr,
            substring_from,
            substring_for,
            ..
        } => {
            let start = substring_from.as_deref();
            let first = substring_for.as_ref().map(|_| &*FIRST);
            std::iter::once(&**expr)
                .chain(start.or(first))
                .chain(substring_for.as_deref())
                .collect()
        }
        Expr::Trim {
            expr,
            trim_what,
            trim_characters,
            ..
        } => std::iter::once(&**expr)
            .chain(trim_what.as_deref())
            .chain(trim_characters.iter().flatten())
            .collect(),
        Expr::Like { expr, pattern, .. }
        | Expr::ILike { expr, pattern, .. }
        | Expr::SimilarTo { expr, pattern, .. }
        | Expr::RLike { expr, pattern, .. } => vec![expr, pattern],
        Expr::Case { .. } => Branches::of_case(expr).results().collect(),
        Expr::MemberOf(member) => vec![&member.value, &member.array],
        _ => Vec::new(),
    }
}

impl<'a> Analyzer<'a> {
    pub(super) fn syntax<'e>(&self, expr: &'e Expr) -> Option<Syntax<'e>> {
        let name = named(expr)?;
        let server = self.schema.server();
        let worded = word(expr)
            .map(|word| function_rules(&format!("{name}:{word}")))
            .filter(|rules| {
                rules
                    .iter()
                    .any(|rule| rule.available(self.dialect, server))
            });
        Some(Syntax {
            rules: worded.unwrap_or_else(|| function_rules(name)),
            args: arguments(expr),
        })
    }

    pub(super) fn syntax_typed(&self, syntax: &Syntax<'_>, scope: &Scope) -> Inferred<Typed> {
        let server = (self.dialect, self.schema.server());
        let open = |rule: &&FunctionRule| {
            let whole = |rule: &FunctionRule| {
                rule.ignores_others(usize::MAX) && rule.available(server.0, server.1)
            };
            syntax.rules.iter().any(whole)
                && !matches!(
                    rule.result,
                    FunctionType::Argument(_) | FunctionType::ArgumentAs(_)
                )
        };
        let (rule, typed) = match agreed(syntax.rules, server, |rule| rule.result).filter(open) {
            Some(rule) => (rule, [None, None]),
            None => match self.syntax_rule(syntax, scope)? {
                Some(found) => found,
                None => return Ok(Typed::UNKNOWN),
            },
        };
        self.ruled_typed(rule, &typed, &syntax.args, scope)
    }

    fn syntax_rule(
        &self,
        syntax: &Syntax<'_>,
        scope: &Scope,
    ) -> Inferred<Option<(&'static FunctionRule, RuleArguments)>> {
        self.applied_rule(syntax.rules, &syntax.args, scope)
    }

    pub(super) fn syntax_explained(&self, expr: &Expr, scope: &Scope) -> Option<RuleRef> {
        let Ok(found) = self.syntax_rule(&self.syntax(expr)?, scope);
        found.map(|(rule, _)| rule.explained())
    }

    pub(super) fn syntax_nullability(
        &self,
        syntax: &Syntax<'_>,
        scope: &Scope,
        facts: &Facts,
    ) -> Option<Nulls> {
        let server = (self.dialect, self.schema.server());
        let rule = agreed(syntax.rules, server, |rule| rule.nullability).or_else(|| {
            let Ok(found) = self.syntax_rule(syntax, scope);
            found.map(|(rule, _)| rule)
        });
        let of = |arg: &&Expr| self.nullability(arg, scope, facts);
        match rule.map_or(FunctionNullability::Strict, |rule| rule.nullability) {
            FunctionNullability::NonNull => Some(Nulls::NON_NULL),
            FunctionNullability::Nullable => {
                let (first, others) = syntax.args.split_first()?;
                let value = of(first);
                let parts = [value, value.may_miss()];
                Some(any_nullable(parts.into_iter().chain(others.iter().map(of))))
            }
            FunctionNullability::Strict => Some(any_nullable(syntax.args.iter().map(of))),
            _ => None,
        }
    }
}
