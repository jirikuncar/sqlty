use std::borrow::Cow;
use std::ops::ControlFlow;

use sqlparser::ast::{
    visit_expressions, BinaryOperator, CopySource, CopyTarget, Expr, Function, FunctionArg,
    FunctionArguments, ObjectName, Set, SetExpr, Spanned, Statement, TableFactor, Visit, Visitor,
};
use sqlparser::tokenizer::Span;

use super::names::{called, object_name};
use super::writes::whole_table;
use crate::diagnostics::Rule;
use crate::rule_patterns::{
    class, follow, given, glob, listed, scan_subject, Candidate, Conditions, Match, State, Word,
    NESTED,
};

pub(super) const GUARDS: [&str; 8] = [
    "pg_",
    "lo_",
    "dblink",
    "copy",
    "role",
    "authorization",
    "md5",
    "sha1",
];

type Finding = (Rule, String, Span);

pub(super) fn findings(stmt: &Statement, searched: Searched) -> Vec<Finding> {
    let mut found = Found {
        searched,
        ..Found::default()
    };
    let _ = stmt.visit(&mut found);
    found.found.sort_by_key(|(at, _)| *at);
    found.found.into_iter().map(|(_, found)| found).collect()
}

#[derive(Clone, Copy, Default)]
pub(super) struct Searched {
    pub(super) guards: bool,
    pub(super) writes: bool,
}

#[derive(Default)]
struct Found {
    searched: Searched,
    found: Vec<(usize, Finding)>,
    visited: usize,
    compared: Vec<Compared>,
    closed: Option<(*const Expr, Span)>,
}

struct Compared {
    expr: *const Expr,
    of_left: bool,
    state: &'static State,
    at: usize,
    calls: Vec<Match>,
}

impl Visitor for Found {
    type Break = ();

    fn pre_visit_statement(&mut self, stmt: &Statement) -> ControlFlow<()> {
        if self.searched.writes {
            if let Some((found, span)) = whole_table(stmt) {
                self.report(self.visited, found, || span);
            }
        }
        if !self.searched.guards {
            return ControlFlow::Continue(());
        }
        match stmt {
            Statement::Copy {
                source, to, target, ..
            } => {
                let source = match source {
                    CopySource::Table { table_name, .. } => table_name.to_string(),
                    CopySource::Query(_) => "(...)".to_string(),
                };
                let mut words = vec!["copy".into(), source.into()];
                words.push(if *to { "to" } else { "from" }.into());
                match target {
                    CopyTarget::Program { command } => {
                        words.extend(["program".into(), command.into()]);
                    }
                    target => words.push(target.to_string().into()),
                }
                self.matched(words, stmt);
            }
            Statement::Set(set) => {
                let text = stmt.to_string();
                let value = set_value(set);
                let words = text
                    .strip_suffix(&value)
                    .unwrap_or(&text)
                    .split_whitespace();
                let words = words.chain([value.as_str()]).map(Cow::Borrowed);
                self.matched(words.collect(), stmt);
            }
            Statement::Update(update) => {
                for assignment in &update.assignments {
                    let column = assignment.target.to_string();
                    if let Some(state) = assigned(&column) {
                        self.assign(state, &column, &assignment.value);
                    }
                }
            }
            Statement::Insert(insert) => {
                if let Some(SetExpr::Values(values)) =
                    insert.source.as_deref().map(|query| &*query.body)
                {
                    let columns = insert.columns.iter().map(object_name).enumerate();
                    let columns: Vec<(usize, &'static State, String)> = columns
                        .filter_map(|(at, column)| Some((at, assigned(&column)?, column)))
                        .collect();
                    for row in &values.rows {
                        for (at, state, column) in &columns {
                            let value = row.content.get(*at).into_iter();
                            value.for_each(|value| self.assign(state, column, value));
                        }
                    }
                }
            }
            _ => {}
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        if !self.searched.guards {
            return ControlFlow::Continue(());
        }
        if let Expr::Function(function) = expr {
            let have = given(NESTED, !self.compared.is_empty());
            self.call(&function.name, arguments(function), have, expr);
        }
        self.open(expr);
        self.visited += 1;
        ControlFlow::Continue(())
    }

    fn post_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        self.close(expr);
        ControlFlow::Continue(())
    }

    fn pre_visit_table_factor(&mut self, factor: &TableFactor) -> ControlFlow<()> {
        if let Some((name, args)) = called(factor).filter(|_| self.searched.guards) {
            self.call(name, args, 0, name);
        }
        ControlFlow::Continue(())
    }
}

impl Found {
    fn open(&mut self, expr: &Expr) {
        if let Some((state, of_left)) = compared(expr) {
            self.compared.push(Compared {
                expr,
                of_left,
                state,
                at: self.visited,
                calls: Vec::new(),
            });
        }
    }

    fn close(&mut self, expr: &Expr) {
        let done = self.compared.pop_if(|open| std::ptr::eq(open.expr, expr));
        let done = done.filter(|done| !done.calls.is_empty());
        if let (Some(done), Expr::BinaryOp { left, right, .. }) = (done, expr) {
            if let Some(outer) = self.compared.last_mut() {
                merge(&mut outer.calls, done.calls.clone());
            }
            let column = if done.of_left { left } else { right }.to_string();
            let found = completed(done.state, ["compare", &column, "", ""], done.calls);
            let found: Vec<Match> = found.collect();
            let span = self.span(expr);
            self.report(done.at, found, || span);
        }
    }

    fn span(&mut self, expr: &Expr) -> Span {
        let (mut left, mut span) = (expr, Span::empty());
        let start = loop {
            match (self.closed, inner(left)) {
                (Some((closed, start)), _) if std::ptr::eq(closed, left) => break start,
                (_, Some((next, right))) => {
                    left = next;
                    span = span.union_opt(&right.map(Expr::span));
                }
                _ => break left.span(),
            }
        };
        let span = span.union(&start);
        self.closed = Some((expr, span));
        span
    }

    fn matched(&mut self, words: Vec<Cow<str>>, stmt: &Statement) {
        let state = scan_subject(words.iter().map(|word| &**word));
        let candidate = Candidate::new(words, 0);
        self.report(self.visited, state.matches(&candidate), || stmt.span());
    }

    fn report(
        &mut self,
        at: usize,
        found: impl IntoIterator<Item = Match>,
        span: impl Fn() -> Span,
    ) {
        let found = found.into_iter();
        self.found
            .extend(found.map(|found| (at, (found.rule, found.message, span()))));
    }

    fn call(
        &mut self,
        name: &ObjectName,
        args: &[FunctionArg],
        have: Conditions,
        source: &impl Spanned,
    ) {
        let (nested, found): (Vec<Match>, Vec<Match>) = calls(name, args, have)
            .into_iter()
            .partition(|found| found.nested);
        if let Some(open) = self.compared.last_mut() {
            merge(&mut open.calls, nested);
        }
        self.report(self.visited, found, || source.span());
    }

    fn assign(&mut self, state: &'static State, column: &str, value: &Expr) {
        let mut nested = Vec::new();
        let _ = visit_expressions(value, |expr| {
            if let Expr::Function(function) = expr {
                let mut found = calls(&function.name, arguments(function), NESTED);
                found.retain(|found| found.nested);
                merge(&mut nested, found);
            }
            ControlFlow::<()>::Continue(())
        });
        let found = completed(state, ["assign", column, "=", ""], nested);
        self.report(self.visited, found, || value.span());
    }
}

fn inner(expr: &Expr) -> Option<(&Expr, Option<&Expr>)> {
    match expr {
        Expr::BinaryOp { left, right, .. }
        | Expr::IsDistinctFrom(left, right)
        | Expr::IsNotDistinctFrom(left, right)
        | Expr::AnyOp { left, right, .. }
        | Expr::AllOp { left, right, .. } => Some((left, Some(right))),
        Expr::Nested(expr)
        | Expr::IsTrue(expr)
        | Expr::IsNotTrue(expr)
        | Expr::IsFalse(expr)
        | Expr::IsNotFalse(expr)
        | Expr::IsNull(expr)
        | Expr::IsNotNull(expr)
        | Expr::IsUnknown(expr)
        | Expr::IsNotUnknown(expr)
        | Expr::IsJson { expr, .. }
        | Expr::IsNormalized { expr, .. } => Some((expr, None)),
        _ => None,
    }
}

fn arguments(function: &Function) -> &[FunctionArg] {
    match &function.args {
        FunctionArguments::List(list) => &list.args,
        _ => &[],
    }
}

fn calls(name: &ObjectName, args: &[FunctionArg], have: Conditions) -> Vec<Match> {
    let ident = name.0.last().and_then(|part| part.as_ident());
    let name = ident.map_or("", |ident| &ident.value);
    const OPEN: usize = class("(");
    const COMMA: usize = class(",");
    let mut state = follow([class("function"), class(name)]);
    if !state.may_match(have) {
        return Vec::new();
    }
    for (at, arg) in args.iter().enumerate() {
        state = state.after(if at == 0 { OPEN } else { COMMA });
        state = state.after(Word::of(arg).class());
    }
    state = args.first().map_or(state.after(OPEN), |_| state);
    state = state.after(class(")"));
    if !state.matched(have) {
        return Vec::new();
    }
    let reads = state.reads(have);
    let mut words: Vec<Cow<str>> = vec!["function".into(), name.into()];
    for (at, arg) in args.iter().enumerate() {
        words.push(if at == 0 { "(" } else { "," }.into());
        let text = (words.len() < reads).then(|| arg.to_string());
        words.push(text.unwrap_or_default().into());
    }
    words.push(")".into());
    state.matches(&Candidate::new(words, have)).collect()
}

fn merge(calls: &mut Vec<Match>, later: Vec<Match>) {
    for call in later {
        if calls.iter().all(|known| known.rule != call.rule) {
            calls.push(call);
        }
    }
}

fn assigned(column: &str) -> Option<&'static State> {
    let state = follow([class("assign"), class(glob(column)), class("="), 0]);
    state.matched(0).then_some(state)
}

fn compared(expr: &Expr) -> Option<(&'static State, bool)> {
    let Expr::BinaryOp { left, op, right } = expr else {
        return None;
    };
    let operator = match op {
        BinaryOperator::Eq => "=",
        BinaryOperator::NotEq => "<>",
        _ => return None,
    };
    [(left, true), (right, false)]
        .into_iter()
        .find_map(|(side, of_left)| {
            let name = match &**side {
                Expr::Identifier(ident) => &ident.value,
                Expr::CompoundIdentifier(parts) => &parts.last()?.value,
                _ => return None,
            };
            let state = follow([class("compare"), class(glob(name)), class(operator), 0]);
            state.matched(0).then_some((state, of_left))
        })
}

fn completed<'w>(
    state: &'static State,
    words: [&'w str; 4],
    calls: Vec<Match>,
) -> impl Iterator<Item = Match> + 'w {
    calls.into_iter().filter_map(move |call| {
        let mut candidate = Candidate::new(words.map(Cow::Borrowed).to_vec(), 0);
        let nested = |_, text: &mut String| text.push_str(&call.message);
        candidate.given = &nested;
        let mut found = state.matches(&candidate);
        found.find(|found| found.rule == call.rule)
    })
}

fn set_value(set: &Set) -> String {
    match set {
        Set::SetRole {
            role_name: Some(role),
            ..
        } => role.to_string(),
        Set::SingleAssignment { values, .. } => listed(values, ", "),
        Set::SetSessionAuthorization(param) => param.to_string(),
        _ => "NONE".to_string(),
    }
}
