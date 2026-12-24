use std::ops::Range;

use rustc_hash::FxHashMap;
use sqlparser::ast::{
    BinaryOperator, Expr, Function, FunctionArg, FunctionArgExpr, FunctionArguments, Ident,
    SelectItem, SetExpr, Statement, Value,
};

use super::{Finding, Rule};
use crate::analyzer::ast::case_results;
use crate::analyzer::{parse_query, SqlDialect};
use crate::catalog::fold;
use crate::ddl::{self, is_punct, is_word, name_parts, unquote, Kind, Piece, Routine};

const TEXT_TYPES: [&str; 7] = [
    "text",
    "varchar",
    "character",
    "char",
    "bpchar",
    "name",
    "citext",
];

const TEXT_FUNCTIONS: [&str; 16] = [
    "array_to_string",
    "btrim",
    "coalesce",
    "concat",
    "concat_ws",
    "left",
    "lower",
    "ltrim",
    "nullif",
    "replace",
    "right",
    "rtrim",
    "substr",
    "substring",
    "trim",
    "upper",
];

const MAX_OPERATORS: usize = 1000;

type Parameters = u128;

pub(super) fn judge(stmt: &ddl::Statement, span: &Range<usize>) -> Vec<Finding> {
    let Some(routine) = stmt.plpgsql_routine() else {
        return Vec::new();
    };
    let mut body = Body::new(&routine);
    for statement in ddl::statements(&routine.body, false) {
        body.statement(&statement.pieces());
    }
    let executed = body.executed;
    (1..)
        .zip(&routine.parameters)
        .filter(|(at, _)| executed & bit(*at) != 0)
        .map(|(at, parameter)| Finding {
            rule: Rule::DynamicExecute,
            message: format!(
                "{} `{}` runs `EXECUTE` on SQL that contains its parameter `{}` unquoted, so whoever chooses the value can add SQL: use `format` with `%I` for a name or `%L` for a value, or pass the value with `USING`",
                routine.kind,
                routine.name.join("."),
                parameter.name.clone().unwrap_or_else(|| format!("${at}")),
            ),
            span: span.clone(),
            fix: Vec::new(),
        })
        .collect()
}

fn folded(name: &Ident) -> String {
    fold(name, SqlDialect::POSTGRES)
}

fn bit(position: u32) -> Parameters {
    1u128.checked_shl(position).unwrap_or_default()
}

fn is_text(type_name: &str) -> bool {
    let word = type_name
        .split(|c: char| !c.is_alphanumeric())
        .next()
        .unwrap_or_default();
    TEXT_TYPES
        .iter()
        .any(|text| word.eq_ignore_ascii_case(text))
}

struct Body<'a> {
    source: &'a str,
    routine: Option<&'a String>,
    carried: FxHashMap<String, Parameters>,
    blocks: Vec<bool>,
    declaring: bool,
    executed: Parameters,
}

impl<'a> Body<'a> {
    fn new(routine: &'a Routine) -> Self {
        let mut carried = FxHashMap::default();
        for (at, parameter) in (1..).zip(&routine.parameters) {
            if parameter.input && is_text(&parameter.type_name) {
                carried.insert(format!("${at}"), bit(at));
                if let Some(name) = &parameter.name {
                    carried.insert(name.clone(), bit(at));
                }
            }
        }
        Body {
            source: &routine.body,
            routine: routine.name.last(),
            carried,
            blocks: Vec::new(),
            declaring: false,
            executed: 0,
        }
    }

    fn statement(&mut self, pieces: &[Piece]) {
        let mut rest = pieces;
        while let Some(next) = self.enter(rest) {
            rest = next;
        }
        if let Some(at) = pieces.iter().position(|p| is_word(p, "execute")) {
            let command = pieces.get(at + 1..).unwrap_or_default();
            let end = top_level(command, |p| {
                ["into", "using", "loop"]
                    .iter()
                    .any(|word| is_word(p, word))
            });
            let command = command.get(..end.unwrap_or(command.len()));
            self.executed |= self.carried_by(command.unwrap_or_default());
        }
        self.assign(rest);
    }

    fn enter<'p, 's>(&mut self, pieces: &'p [Piece<'s>]) -> Option<&'p [Piece<'s>]> {
        let (first, rest) = pieces.split_first()?;
        let after = |word: &str| {
            let at = top_level(rest, |p| is_word(p, word))?;
            rest.get(at + 1..)
        };
        match first.1.to_ascii_lowercase().as_str() {
            "<" => pieces.get(5..),
            "declare" => {
                self.declaring = true;
                Some(rest)
            }
            "begin" => {
                self.declaring = false;
                self.open(false);
                Some(rest)
            }
            "exception" => {
                self.blocks.pop();
                self.open(true);
                Some(rest)
            }
            "else" => Some(rest),
            "loop" => {
                self.open(true);
                Some(rest)
            }
            "if" | "case" => {
                self.open(true);
                after("then")
            }
            "elsif" | "elseif" | "when" => after("then"),
            "for" | "while" => {
                self.open(true);
                after("loop")
            }
            "foreach" => {
                self.open(true);
                self.iterate(rest);
                after("loop")
            }
            "end" => {
                self.blocks.pop();
                None
            }
            _ => None,
        }
    }

    fn conditional(&self) -> bool {
        self.blocks.last().copied().unwrap_or_default()
    }

    fn open(&mut self, conditional: bool) {
        self.blocks.push(conditional || self.conditional());
    }

    fn iterate(&mut self, header: &[Piece]) {
        let from = top_level(header, |p| is_word(p, "array"));
        let to = top_level(header, |p| is_word(p, "loop"));
        if let (Some(name), Some(from), Some(to)) = (header.first(), from, to) {
            let carried = self.carried_by(header.get(from + 1..to).unwrap_or_default());
            self.store(unquote(name.1), carried);
        }
    }

    fn assign(&mut self, pieces: &[Piece]) {
        let refs: Vec<&Piece> = pieces.iter().take(3).collect();
        let (name, used) = name_parts(&refs);
        let Some(name) = self.variable(&name) else {
            return;
        };
        let Some(rest) = pieces.get(used..) else {
            return;
        };
        let operator = match self.declaring {
            true => top_level(rest, |p| {
                is_punct(p, "=") || is_word(p, "default") || is_word(p, "for")
            }),
            false => match rest {
                [equals, ..] if is_punct(equals, "=") => Some(0),
                [colon, equals, ..] if is_punct(colon, ":") && is_punct(equals, "=") => Some(1),
                _ => return,
            },
        };
        let value = operator.and_then(|at| rest.get(at + 1..));
        let carried = self.carried_by(value.unwrap_or_default());
        self.store(name, carried);
    }

    fn store(&mut self, name: String, carried: Parameters) {
        let kept = match self.conditional() {
            true => self.carried.get(&name).copied().unwrap_or_default(),
            false => 0,
        };
        self.carried.insert(name, carried | kept);
    }

    fn variable(&self, parts: &[String]) -> Option<String> {
        match parts {
            [name] => Some(name.clone()),
            [routine, name] if Some(routine) == self.routine => Some(name.clone()),
            _ => None,
        }
    }

    fn carried_by(&self, pieces: &[Piece]) -> Parameters {
        self.expression(pieces)
            .map_or(0, |expr| self.reaches(&expr))
    }

    fn expression(&self, pieces: &[Piece]) -> Option<Expr> {
        let (first, last) = (pieces.first()?, pieces.last()?);
        if pieces.iter().filter(|p| p.0 == Kind::Punct).count() > MAX_OPERATORS {
            return None;
        }
        let at = |text: &str| text.as_ptr() as usize - self.source.as_ptr() as usize;
        let text = self.source.get(at(first.1)..at(last.1) + last.1.len())?;
        let parsed = parse_query(&format!("SELECT {text}"), SqlDialect::POSTGRES)?;
        let Some(Statement::Query(query)) = parsed.into_iter().next() else {
            return None;
        };
        let SetExpr::Select(select) = *query.body else {
            return None;
        };
        match select.projection.into_iter().next()? {
            SelectItem::UnnamedExpr(expr) => Some(expr),
            _ => None,
        }
    }

    #[recursive::recursive]
    fn reaches(&self, expr: &Expr) -> Parameters {
        let held = |name: &str| self.carried.get(name).copied().unwrap_or_default();
        match expr {
            Expr::Identifier(name) => held(&folded(name)),
            Expr::CompoundIdentifier(parts) => {
                let parts: Vec<String> = parts.iter().map(folded).collect();
                self.variable(&parts).map_or(0, |name| held(&name))
            }
            Expr::Value(value) => match &value.value {
                Value::Placeholder(name) => held(name),
                _ => 0,
            },
            Expr::Nested(inner) => self.reaches(inner),
            Expr::Cast {
                expr, data_type, ..
            } if is_text(&data_type.to_string()) => self.reaches(expr),
            Expr::BinaryOp {
                left,
                op: BinaryOperator::StringConcat,
                right,
            } => self.reaches(left) | self.reaches(right),
            Expr::Trim { expr, .. } | Expr::Substring { expr, .. } => self.reaches(expr),
            Expr::Case {
                conditions,
                else_result,
                ..
            } => case_results(conditions, else_result.as_deref())
                .fold(0, |all, result| all | self.reaches(result)),
            Expr::Function(call) => self.call(call),
            _ => 0,
        }
    }

    fn call(&self, call: &Function) -> Parameters {
        let FunctionArguments::List(list) = &call.args else {
            return 0;
        };
        let arguments: Vec<&Expr> = list
            .args
            .iter()
            .filter_map(|arg| match arg {
                FunctionArg::Unnamed(FunctionArgExpr::Expr(expr)) => Some(expr),
                _ => None,
            })
            .collect();
        let name = call.name.0.last().and_then(|part| part.as_ident());
        let name = name.map(folded).unwrap_or_default();
        let copied: Vec<&Expr> = match name.as_str() {
            "format" => {
                let constant = arguments.first().and_then(|text| constant(text));
                let raw = raw_arguments(&constant.unwrap_or_default());
                std::iter::once(0)
                    .chain(raw)
                    .filter_map(|at| arguments.get(at).copied())
                    .collect()
            }
            name if TEXT_FUNCTIONS.contains(&name) => arguments,
            _ => Vec::new(),
        };
        copied.iter().fold(0, |all, expr| all | self.reaches(expr))
    }
}

fn top_level(pieces: &[Piece], wanted: impl Fn(&Piece) -> bool) -> Option<usize> {
    let mut depth = 0usize;
    pieces.iter().position(|piece| {
        match piece.1 {
            "(" | "[" => depth += 1,
            ")" | "]" => depth = depth.saturating_sub(1),
            _ => return depth == 0 && wanted(piece),
        }
        false
    })
}

#[recursive::recursive]
fn constant(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Nested(inner) => constant(inner),
        Expr::BinaryOp {
            left,
            op: BinaryOperator::StringConcat,
            right,
        } => Some(constant(left)? + &constant(right)?),
        Expr::Value(value) => match &value.value {
            Value::SingleQuotedString(text) | Value::EscapedStringLiteral(text) => {
                Some(text.clone())
            }
            Value::DollarQuotedString(text) => Some(text.value.clone()),
            _ => None,
        },
        _ => None,
    }
}

fn raw_arguments(format: &str) -> Vec<usize> {
    let mut raw = Vec::new();
    let mut next: usize = 1;
    let mut rest = format;
    while let Some((_, spec)) = rest.split_once('%') {
        if let Some(after) = spec.strip_prefix('%') {
            rest = after;
            continue;
        }
        let digits = spec.trim_start_matches(|c: char| c.is_ascii_digit());
        let position = spec.strip_suffix(digits).and_then(|n| n.parse().ok());
        let spec = match (position, digits.strip_prefix('$')) {
            (Some(position), Some(after)) => {
                next = position;
                after
            }
            _ => spec,
        };
        let spec = spec.trim_start_matches(|c: char| c == '-' || c.is_ascii_digit());
        let spec = spec.strip_prefix('*').map_or(spec, |after| {
            next = next.saturating_add(1);
            after
        });
        if spec.starts_with('s') {
            raw.push(next);
        }
        next = next.saturating_add(1);
        rest = spec;
    }
    raw
}
