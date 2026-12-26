use std::borrow::Cow;
use std::ops::ControlFlow;

use sqlparser::ast::{
    visit_expressions, BinaryOperator, CopySource, CopyTarget, Expr, Function, FunctionArg,
    FunctionArguments, ObjectName, Set, SetExpr, Spanned, Statement, TableFactor, Visit, Visitor,
};
use sqlparser::tokenizer::Span;

use super::names::{called, object_name};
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

pub(super) fn findings(stmt: &Statement) -> Vec<Finding> {
    let mut found = Found::default();
    let _ = stmt.visit(&mut found);
    found.found
}

#[derive(Default)]
struct Found {
    found: Vec<Finding>,
    compared: Vec<Compared>,
}

struct Compared {
    expr: *const Expr,
    of_left: bool,
    state: &'static State,
    slot: usize,
    calls: Vec<Match>,
}

impl Visitor for Found {
    type Break = ();

    fn pre_visit_statement(&mut self, stmt: &Statement) -> ControlFlow<()> {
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
                self.matched(words, stmt.span());
            }
            Statement::Set(set) => {
                let text = stmt.to_string();
                let value = set_value(set);
                let words = text
                    .strip_suffix(&value)
                    .unwrap_or(&text)
                    .split_whitespace();
                let words = words.chain([value.as_str()]).map(Cow::Borrowed);
                self.matched(words.collect(), stmt.span());
            }
            Statement::Update(update) => {
                for assignment in &update.assignments {
                    let column = assignment.target.to_string();
                    self.assigned(&column, &assignment.value);
                }
            }
            Statement::Insert(insert) => {
                if let Some(SetExpr::Values(values)) =
                    insert.source.as_deref().map(|query| &*query.body)
                {
                    let columns = insert.columns.iter().map(object_name).enumerate();
                    let columns = columns.filter(|(_, column)| !glob(column).is_empty());
                    let columns: Vec<(usize, String)> = columns.collect();
                    for row in &values.rows {
                        for (at, column) in &columns {
                            let value = row.content.get(*at).into_iter();
                            value.for_each(|value| self.assigned(column, value));
                        }
                    }
                }
            }
            _ => {}
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        if let Expr::Function(function) = expr {
            let have = given(NESTED, !self.compared.is_empty());
            self.call(&function.name, arguments(function), have, expr.span());
        }
        self.open(expr);
        ControlFlow::Continue(())
    }

    fn post_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        self.close(expr);
        ControlFlow::Continue(())
    }

    fn pre_visit_table_factor(&mut self, factor: &TableFactor) -> ControlFlow<()> {
        if let Some((name, args)) = called(factor) {
            self.call(name, args, 0, name.span());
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
                slot: self.found.len(),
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
            let found = found.map(|found| (found.rule, found.message, expr.span()));
            self.found.splice(done.slot..done.slot, found);
        }
    }

    fn matched(&mut self, words: Vec<Cow<str>>, span: Span) {
        let state = scan_subject(words.iter().map(|word| &**word));
        let candidate = Candidate::new(words, 0);
        self.report(state.matches(&candidate), span);
    }

    fn report(&mut self, found: impl IntoIterator<Item = Match>, span: Span) {
        let found = found.into_iter();
        self.found
            .extend(found.map(|found| (found.rule, found.message, span)));
    }

    fn call(&mut self, name: &ObjectName, args: &[FunctionArg], have: Conditions, span: Span) {
        let (nested, found): (Vec<Match>, Vec<Match>) = calls(name, args, have)
            .into_iter()
            .partition(|found| found.nested);
        if let Some(open) = self.compared.last_mut() {
            merge(&mut open.calls, nested);
        }
        self.report(found, span);
    }

    fn assigned(&mut self, column: &str, value: &Expr) {
        let state = follow([class("assign"), class(glob(column)), class("="), 0]);
        if !state.matched(0) {
            return;
        }
        let mut nested = Vec::new();
        let _ = visit_expressions(value, |expr| {
            if let Expr::Function(function) = expr {
                let mut found = calls(&function.name, arguments(function), NESTED);
                found.retain(|found| found.nested);
                merge(&mut nested, found);
            }
            ControlFlow::<()>::Continue(())
        });
        self.report(
            completed(state, ["assign", column, "=", ""], nested),
            value.span(),
        );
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
        candidate.given = call.message.into();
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
