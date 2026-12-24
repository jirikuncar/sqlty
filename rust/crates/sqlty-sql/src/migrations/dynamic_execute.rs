use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use rustc_hash::{FxHashMap, FxHashSet};
use sqlparser::ast::{
    BinaryOperator, Expr, Function, FunctionArg, FunctionArgExpr, FunctionArguments, Ident,
    SelectItem, Statement, Value,
};

use super::{Finding, Rule};
use crate::analyzer::ast::case_results;
use crate::analyzer::{parse_ddl, SqlDialect};
use crate::catalog::fold;
use crate::ddl::{self, is_punct, is_word, name_parts, top_level, unquote, Kind, Piece, Routine};

const TEXT_TYPES: [&str; 7] = [
    "text",
    "varchar",
    "character",
    "char",
    "bpchar",
    "name",
    "citext",
];

const TEXT_FUNCTIONS: [&str; 14] = [
    "array_to_string",
    "btrim",
    "coalesce",
    "concat",
    "concat_ws",
    "left",
    "lower",
    "ltrim",
    "right",
    "rtrim",
    "substr",
    "substring",
    "trim",
    "upper",
];

const MAX_OPERATORS: usize = 1000;

const MAX_FRAMES: usize = 100;

type Parameters = u128;

const NOT_TEXT: Parameters = 1;

pub(super) fn judge(stmt: &ddl::Statement, span: &Range<usize>) -> Vec<Finding> {
    let Some(routine) = stmt.plpgsql_routine() else {
        return Vec::new();
    };
    let mut body = Body::new(&routine);
    for statement in ddl::statements(&routine.body, false) {
        body.statement(&statement.pieces());
        if body.frames.len() > MAX_FRAMES {
            break;
        }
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
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .next()
        .unwrap_or_default();
    TEXT_TYPES
        .iter()
        .any(|text| word.eq_ignore_ascii_case(text))
}

#[derive(Default)]
struct Frame {
    skippable: bool,
    before: BTreeMap<String, Parameters>,
    written: BTreeSet<String>,
    after: BTreeMap<String, Parameters>,
    declared: Vec<(String, Parameters)>,
}

struct Body<'a> {
    source: &'a str,
    qualifiers: FxHashSet<String>,
    carried: FxHashMap<String, Parameters>,
    frames: Vec<Frame>,
    declaring: bool,
    executed: Parameters,
}

impl<'a> Body<'a> {
    fn new(routine: &'a Routine) -> Self {
        let mut carried = FxHashMap::default();
        for (at, parameter) in (1..).zip(&routine.parameters) {
            let value = match (is_text(&parameter.type_name), parameter.input) {
                (true, true) => bit(at),
                (true, false) => 0,
                (false, _) => NOT_TEXT,
            };
            let names = [Some(format!("${at}")), parameter.name.clone()];
            carried.extend(names.into_iter().flatten().map(|name| (name, value)));
        }
        Body {
            source: &routine.body,
            qualifiers: routine.name.last().cloned().into_iter().collect(),
            carried,
            frames: Vec::new(),
            declaring: false,
            executed: 0,
        }
    }

    fn statement(&mut self, pieces: &[Piece]) {
        let mut rest = pieces;
        while let Some(next) = self.enter(rest) {
            rest = next;
        }
        self.execute(rest);
        match self.declaring {
            true => self.declare(rest),
            false => self.assign(rest),
        }
        self.select_into(rest);
    }

    fn enter<'p, 's>(&mut self, pieces: &'p [Piece<'s>]) -> Option<&'p [Piece<'s>]> {
        let (first, rest) = pieces.split_first()?;
        let then = || split_at_word(rest, "then").map(|(_, body)| body);
        match first.1.to_ascii_lowercase().as_str() {
            "#" => pieces.get(3..),
            "<" => {
                self.qualifiers.extend(pieces.get(2).map(|p| unquote(p.1)));
                pieces.get(5..)
            }
            "declare" => {
                if !self.declaring {
                    self.open(false);
                }
                self.declaring = true;
                Some(rest)
            }
            "begin" => {
                if !self.declaring {
                    self.open(false);
                }
                self.declaring = false;
                Some(rest)
            }
            "exception" if rest.first().is_some_and(|p| is_word(p, "when")) => {
                self.handle();
                Some(rest)
            }
            "if" | "case" => {
                self.open(true);
                then()
            }
            "elsif" | "elseif" | "when" => {
                self.end_branch();
                then()
            }
            "else" => {
                self.end_branch();
                Some(rest)
            }
            "loop" => {
                self.open(true);
                Some(rest)
            }
            "for" | "foreach" | "while" => {
                self.open(true);
                let (header, body) = split_at_word(rest, "loop").unwrap_or((rest, &[]));
                self.execute(header);
                self.iterate(header);
                Some(body)
            }
            "end" => {
                self.close();
                Some(&[])
            }
            _ => None,
        }
    }

    fn open(&mut self, skippable: bool) {
        self.frames.push(Frame {
            skippable,
            ..Frame::default()
        });
    }

    fn end_branch(&mut self) {
        let Some(frame) = self.frames.last_mut() else {
            return;
        };
        for name in std::mem::take(&mut frame.written) {
            let before = frame.before.get(&name).copied().unwrap_or_default();
            let written = self.carried.insert(name.clone(), before);
            *frame.after.entry(name).or_default() |= written.unwrap_or_default();
        }
    }

    fn handle(&mut self) {
        self.end_branch();
        if let Some(frame) = self.frames.last_mut() {
            frame.skippable = true;
            for (name, before) in &mut frame.before {
                *before |= frame.after.get(name).copied().unwrap_or_default();
                self.carried.insert(name.clone(), *before);
            }
        }
    }

    fn close(&mut self) {
        self.end_branch();
        let Some(frame) = self.frames.pop() else {
            return;
        };
        let declared: BTreeSet<&String> = frame.declared.iter().map(|(name, _)| name).collect();
        for (name, after) in &frame.after {
            if !declared.contains(name) {
                let skipped = frame.before.get(name).filter(|_| frame.skippable);
                self.store(name.clone(), after | skipped.copied().unwrap_or_default());
            }
        }
        for (name, outer) in frame.declared.into_iter().rev() {
            self.carried.insert(name, outer);
        }
    }

    fn store(&mut self, name: String, carried: Parameters) {
        let held = self.carried.get(&name).copied().unwrap_or_default();
        let carried = match held & NOT_TEXT {
            0 => carried,
            _ => NOT_TEXT,
        };
        let before = self.carried.insert(name.clone(), carried);
        if let Some(frame) = self.frames.last_mut() {
            let first = frame.before.entry(name.clone());
            first.or_insert(before.unwrap_or_default());
            frame.written.insert(name);
        }
    }

    fn execute(&mut self, pieces: &[Piece]) {
        if let Some(at) = pieces.iter().position(|p| is_word(p, "execute")) {
            let command = pieces.get(at + 1..).unwrap_or_default();
            let end = top_level(command, |p| is_word(p, "into") || is_word(p, "using"));
            let command = command.get(..end.unwrap_or(command.len()));
            self.executed |= self.carried_by(command.unwrap_or_default());
        }
    }

    fn iterate(&mut self, header: &[Piece]) {
        let Some((targets, _)) = split_at_word(header, "in") else {
            return;
        };
        let carried = split_at_word(header, "array").map_or(0, |(_, list)| self.carried_by(list));
        self.store_all(&target_list(targets).0, carried);
    }

    fn select_into(&mut self, pieces: &[Piece]) {
        let table = |p: &Piece| is_word(p, "insert") || is_word(p, "merge");
        let mut rest = pieces;
        while let Some((selected, targets)) = split_at_word(rest, "into") {
            if !selected.last().is_some_and(table) {
                return self.store_selected(selected, targets);
            }
            rest = targets;
        }
    }

    fn store_selected(&mut self, selected: &[Piece], targets: &[Piece]) {
        let targets = match targets.split_first() {
            Some((strict, rest)) if is_word(strict, "strict") => rest,
            _ => targets,
        };
        let (names, clauses) = target_list(targets);
        let reads = |pieces: &[Piece]| top_level(pieces, |p| is_word(p, "from")).is_some();
        let value = match (selected, names.as_slice()) {
            _ if reads(selected) || reads(clauses) => 0,
            ([select], [_]) if is_word(select, "select") => self.carried_by(clauses),
            ([select, value @ ..], [_]) if is_word(select, "select") => self.carried_by(value),
            _ => 0,
        };
        self.store_all(&names, value);
    }

    fn store_all(&mut self, names: &[Vec<String>], carried: Parameters) {
        for name in names
            .iter()
            .filter_map(|name| self.variable(name))
            .collect::<Vec<_>>()
        {
            self.store(name, carried);
        }
    }

    fn declare(&mut self, pieces: &[Piece]) {
        let Some((name, rest)) = pieces.split_first() else {
            return;
        };
        let value = top_level(rest, |p| {
            is_punct(p, "=") || is_word(p, "default") || is_word(p, "for")
        })
        .and_then(|at| rest.get(at + 1..));
        let refs: Vec<&Piece> = rest
            .iter()
            .filter(|p| !is_word(p, "constant"))
            .take(5)
            .collect();
        let declared_type = name_parts(&refs).0.pop().unwrap_or_default();
        let carried = match is_text(&declared_type) || declared_type == "alias" {
            true => self.carried_by(value.unwrap_or_default()),
            false => NOT_TEXT,
        };
        let name = unquote(name.1);
        let outer = self.carried.insert(name.clone(), carried);
        if let Some(frame) = self.frames.last_mut() {
            frame.declared.push((name, outer.unwrap_or_default()));
        }
    }

    fn assign(&mut self, pieces: &[Piece]) {
        let refs: Vec<&Piece> = pieces.iter().take(3).collect();
        let (name, used) = name_parts(&refs);
        let value = match pieces.get(used..) {
            Some([equals, value @ ..]) if is_punct(equals, "=") => value,
            Some([colon, equals, value @ ..]) if is_punct(colon, ":") && is_punct(equals, "=") => {
                value
            }
            _ => return,
        };
        if let Some(name) = self.variable(&name) {
            self.store(name, self.carried_by(value));
        }
    }

    fn variable(&self, parts: &[String]) -> Option<String> {
        match parts {
            [name] => Some(name.clone()),
            [qualifier, name] if self.qualifiers.contains(qualifier) => Some(name.clone()),
            _ => None,
        }
    }

    fn carried_by(&self, pieces: &[Piece]) -> Parameters {
        self.expression(pieces)
            .map_or(0, |expr| self.reaches(&expr) & !NOT_TEXT)
    }

    fn expression(&self, pieces: &[Piece]) -> Option<Expr> {
        let (first, last) = (pieces.first()?, pieces.last()?);
        if pieces.iter().filter(|p| p.0 == Kind::Punct).count() > MAX_OPERATORS {
            return None;
        }
        let at = |text: &str| text.as_ptr() as usize - self.source.as_ptr() as usize;
        let text = self.source.get(at(first.1)..at(last.1) + last.1.len())?;
        let parsed = parse_ddl(&format!("SELECT {text}"), SqlDialect::POSTGRES);
        let projection = match parsed.unwrap_or_default().as_slice() {
            [Statement::Query(query)] => query.body.as_select()?.projection.first()?.clone(),
            _ => return None,
        };
        match projection {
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
            Expr::Nested(inner)
            | Expr::Collate { expr: inner, .. }
            | Expr::CompoundFieldAccess { root: inner, .. } => self.reaches(inner),
            Expr::Array(array) => array.elem.iter().fold(0, |all, e| all | self.reaches(e)),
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
        let copied: BTreeSet<usize> = match name.as_str() {
            "format" => {
                let constant = arguments.first().and_then(|text| constant(text));
                raw_arguments(&constant.unwrap_or_default())
            }
            "nullif" => BTreeSet::from([0]),
            "replace" => BTreeSet::from([0, 2]),
            name if TEXT_FUNCTIONS.contains(&name) => (0..arguments.len()).collect(),
            _ => BTreeSet::new(),
        };
        copied
            .iter()
            .filter_map(|at| arguments.get(*at))
            .fold(0, |all, expr| all | self.reaches(expr))
    }
}

fn target_list<'p, 's>(mut pieces: &'p [Piece<'s>]) -> (Vec<Vec<String>>, &'p [Piece<'s>]) {
    let mut names = Vec::new();
    loop {
        let refs: Vec<&Piece> = pieces.iter().take(5).collect();
        let (name, used) = name_parts(&refs);
        names.push(name);
        pieces = pieces.get(used..).unwrap_or_default();
        match pieces.split_first() {
            Some((comma, rest)) if is_punct(comma, ",") => pieces = rest,
            _ => return (names, pieces),
        }
    }
}

fn split_at_word<'p, 's>(
    pieces: &'p [Piece<'s>],
    word: &str,
) -> Option<(&'p [Piece<'s>], &'p [Piece<'s>])> {
    let at = top_level(pieces, |p| is_word(p, word))?;
    Some((pieces.get(..at)?, pieces.get(at + 1..)?))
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

fn raw_arguments(format: &str) -> BTreeSet<usize> {
    let mut raw = BTreeSet::from([0]);
    let mut next: usize = 1;
    let mut rest = format;
    while let Some((_, spec)) = rest.split_once('%') {
        if let Some(after) = spec.strip_prefix('%') {
            rest = after;
            continue;
        }
        let (position, spec) = argument_position(spec);
        next = position.unwrap_or(next);
        let mut spec = spec.trim_start_matches(|c: char| c == '-' || c.is_ascii_digit());
        if let Some(width) = spec.strip_prefix('*') {
            let (width_position, after) = argument_position(width);
            spec = after;
            next = match (position, width_position) {
                (Some(_), _) => next,
                (None, Some(width)) => width.saturating_add(1),
                (None, None) => next.saturating_add(1),
            };
        }
        if spec.starts_with('s') {
            raw.insert(next);
        }
        next = next.saturating_add(1);
        rest = spec;
    }
    raw
}

fn argument_position(spec: &str) -> (Option<usize>, &str) {
    let after = spec.trim_start_matches(|c: char| c.is_ascii_digit());
    let digits = spec.strip_suffix(after).unwrap_or_default();
    match (digits.parse().ok(), after.strip_prefix('$')) {
        (Some(position), Some(after)) => (Some(position), after),
        _ => (None, spec),
    }
}
