use std::borrow::Cow;
use std::ops::ControlFlow;

use sqlparser::ast::{
    visit_expressions, BinaryOperator, CopySource, CopyTarget, Expr, Function, FunctionArg,
    FunctionArgExpr, FunctionArguments, ObjectName, SetExpr, Spanned, Statement, TableFactor,
    Value, Visit, Visitor,
};
use sqlparser::tokenizer::Span;

use crate::ddl;
use crate::diagnostics::Rule;
use crate::rule_patterns::{matches, wanted, Candidate, Subject};

const WEAK_HASHES: [&str; 2] = ["md5", "sha1"];

const CREDENTIALS: [&str; 2] = ["password", "passwd"];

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

pub(super) fn findings(stmt: &Statement) -> Vec<(Rule, String, Span)> {
    let mut found = Found(Vec::new());
    let _ = stmt.visit(&mut found);
    found.0
}

struct Found(Vec<(Rule, String, Span)>);

impl Visitor for Found {
    type Break = ();

    fn pre_visit_statement(&mut self, stmt: &Statement) -> ControlFlow<()> {
        match stmt {
            Statement::Copy {
                source, to, target, ..
            } => {
                let source = match source {
                    CopySource::Table { table_name, .. } => table_name.to_string(),
                    CopySource::Query(query) => query.to_string(),
                };
                let mut words = vec!["copy".into(), source.into()];
                words.push(if *to { "to" } else { "from" }.into());
                match target {
                    CopyTarget::Program { command } => {
                        words.extend(["program".into(), command.into()]);
                    }
                    target => words.push(target.to_string().into()),
                }
                self.matched(Subject::Query, words, stmt.span());
            }
            Statement::Set(_) => {
                let text = stmt.to_string();
                for set in ddl::statements(&text, false) {
                    let words = set.tokens().into_iter().map(Cow::Borrowed).collect();
                    self.matched(Subject::Query, words, stmt.span());
                }
            }
            Statement::Update(update) => {
                for assignment in &update.assignments {
                    self.written(&assignment.target.to_string(), &assignment.value);
                }
            }
            Statement::Insert(insert) => {
                if let Some(SetExpr::Values(values)) =
                    insert.source.as_deref().map(|query| &*query.body)
                {
                    for row in &values.rows {
                        for (column, value) in insert.columns.iter().zip(&row.content) {
                            self.written(&last(column), value);
                        }
                    }
                }
            }
            _ => {}
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_table_factor(&mut self, factor: &TableFactor) -> ControlFlow<()> {
        match factor {
            TableFactor::Table {
                name,
                args: Some(args),
                ..
            } => self.call(name, &args.args, name.span()),
            TableFactor::Function { name, args, .. } => self.call(name, args, name.span()),
            _ => {}
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        match expr {
            Expr::Function(function) => {
                let args = match &function.args {
                    FunctionArguments::List(list) => list.args.as_slice(),
                    _ => &[],
                };
                self.call(&function.name, args, expr.span());
            }
            Expr::BinaryOp {
                left,
                op: BinaryOperator::Eq | BinaryOperator::NotEq,
                right,
            } => {
                for (column, value) in [(left, right), (right, left)] {
                    if let Some(hash) = credential(column).then(|| weak_hash(value)).flatten() {
                        self.0.push((
                            Rule::WeakCredentialHash,
                            format!("`{column}` is compared with `{hash}`, {WEAK}"),
                            expr.span(),
                        ));
                        break;
                    }
                }
            }
            _ => {}
        }
        ControlFlow::Continue(())
    }
}

const WEAK: &str = "which a GPU reverses for most passwords in hours: hash it with `crypt(..., gen_salt('bf'))` or in the application with Argon2 or bcrypt";

impl Found {
    fn matched(&mut self, subject: Subject, words: Vec<Cow<str>>, span: Span) {
        let found = matches(&Candidate::new(subject, words)).into_iter();
        self.0
            .extend(found.map(|found| (found.rule, found.message, span)));
    }

    fn call(&mut self, name: &ObjectName, args: &[FunctionArg], span: Span) {
        let name = last(name);
        if !wanted(Subject::Function, &name) {
            return;
        }
        let mut words = vec!["function".into(), name.into(), "(".into()];
        for (at, arg) in args.iter().enumerate() {
            words.extend((at > 0).then_some(",".into()));
            words.push(arg.to_string().into());
        }
        words.push(")".into());
        self.matched(Subject::Function, words, span);
    }

    fn written(&mut self, column: &str, value: &Expr) {
        if let Some(hash) = credential_name(column).then(|| weak_hash(value)).flatten() {
            self.0.push((
                Rule::WeakCredentialHash,
                format!("`{column}` is written as `{hash}`, {WEAK}"),
                value.span(),
            ));
        }
    }
}

fn last(name: &ObjectName) -> String {
    name.0
        .last()
        .and_then(|part| part.as_ident())
        .map(|ident| ident.value.to_lowercase())
        .unwrap_or_default()
}

fn credential(expr: &Expr) -> bool {
    match expr {
        Expr::Identifier(ident) => credential_name(&ident.value),
        Expr::CompoundIdentifier(parts) => parts
            .last()
            .is_some_and(|part| credential_name(&part.value)),
        _ => false,
    }
}

fn credential_name(name: &str) -> bool {
    let name = name.to_lowercase();
    CREDENTIALS.iter().any(|word| name.contains(word))
}

fn weak_hash(expr: &Expr) -> Option<String> {
    let mut hash = None;
    let _ = visit_expressions(expr, |expr| {
        if let Expr::Function(function) = expr {
            let name = last(&function.name);
            if WEAK_HASHES.contains(&name.as_str()) {
                hash = Some(format!("{name}()"));
                return ControlFlow::Break(());
            }
            let algorithm = string_arg(function, 1).map(|algorithm| algorithm.to_lowercase());
            if let Some(algorithm) =
                algorithm.filter(|a| name == "digest" && WEAK_HASHES.contains(&a.as_str()))
            {
                hash = Some(format!("digest(..., '{algorithm}')"));
                return ControlFlow::Break(());
            }
        }
        ControlFlow::Continue(())
    });
    hash
}

fn arg(function: &Function, at: usize) -> Option<&Expr> {
    let FunctionArguments::List(list) = &function.args else {
        return None;
    };
    match list.args.get(at)? {
        FunctionArg::Unnamed(FunctionArgExpr::Expr(expr)) => Some(expr),
        _ => None,
    }
}

fn string_arg(function: &Function, at: usize) -> Option<String> {
    match arg(function, at)? {
        Expr::Value(value) => match &value.value {
            Value::SingleQuotedString(text) => Some(text.to_lowercase()),
            _ => None,
        },
        _ => None,
    }
}
