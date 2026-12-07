use std::ops::ControlFlow;

use sqlparser::ast::{
    visit_expressions, BinaryOperator, ContextModifier, CopyTarget, Expr, Function, FunctionArg,
    FunctionArgExpr, FunctionArguments, ObjectName, Set, SetExpr, SetSessionAuthorizationParamKind,
    Spanned, Statement, TableFactor, Value, Visit, Visitor,
};
use sqlparser::tokenizer::Span;

use super::api::contains_ignore_case;
use crate::diagnostics::Rule;

const SERVER_FUNCTIONS: [&str; 13] = [
    "dblink",
    "dblink_exec",
    "dblink_open",
    "dblink_send_query",
    "lo_export",
    "lo_import",
    "pg_file_rename",
    "pg_file_unlink",
    "pg_file_write",
    "pg_ls_dir",
    "pg_read_binary_file",
    "pg_read_file",
    "pg_stat_file",
];

const WEAK_HASHES: [&str; 2] = ["md5", "sha1"];

const CREDENTIALS: [&str; 2] = ["password", "passwd"];

const GUARDS: [&[u8]; 8] = [
    b"pg_",
    b"lo_",
    b"dblink",
    b"copy",
    b"role",
    b"authorization",
    b"md5",
    b"sha1",
];

pub(super) fn findings(stmt: &Statement, text: &str) -> Vec<(Rule, String, Span)> {
    if !GUARDS.iter().any(|guard| contains_ignore_case(text, guard)) {
        return Vec::new();
    }
    let mut found = Found(Vec::new());
    let _ = stmt.visit(&mut found);
    found.0
}

struct Found(Vec<(Rule, String, Span)>);

impl Visitor for Found {
    type Break = ();

    fn pre_visit_statement(&mut self, stmt: &Statement) -> ControlFlow<()> {
        match stmt {
            Statement::Copy { target, .. } => {
                let how = match target {
                    CopyTarget::Program { .. } => "runs a program on the database server",
                    CopyTarget::File { .. } => "reads or writes a file on the database server",
                    CopyTarget::Stdin | CopyTarget::Stdout => return ControlFlow::Continue(()),
                };
                self.0.push((
                    Rule::ServerAccess,
                    format!("`COPY` {how}, with the privileges of the database: copy `FROM STDIN` or `TO STDOUT` through the driver"),
                    stmt.span(),
                ));
            }
            Statement::Set(Set::SetRole {
                role_name: Some(_),
                context_modifier,
            }) if *context_modifier != Some(ContextModifier::Local) => self.role(stmt),
            Statement::Set(Set::SingleAssignment {
                scope, variable, ..
            }) if *scope != Some(ContextModifier::Local) && last(variable) == "role" => {
                self.role(stmt);
            }
            Statement::Set(Set::SetSessionAuthorization(param))
                if param.kind != SetSessionAuthorizationParamKind::Default =>
            {
                self.role(stmt);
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
        if let TableFactor::Table {
            name,
            args: Some(_),
            ..
        } = factor
        {
            self.server_function(&last(name), name.span());
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        match expr {
            Expr::Function(function) => {
                let name = last(&function.name);
                self.server_function(&name, expr.span());
                if name == "set_config"
                    && string_arg(function, 0).as_deref() == Some("role")
                    && !matches!(arg(function, 2), Some(Expr::Value(value)) if value.value == Value::Boolean(true))
                {
                    self.0.push((
                        Rule::SetRole,
                        "`set_config('role', ..., false)` changes the privileges of every later query on the connection, including those of other requests that reuse it: connect as the role, or pass `true` to scope it to the transaction".to_string(),
                        expr.span(),
                    ));
                }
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
    fn role(&mut self, stmt: &Statement) {
        self.0.push((
            Rule::SetRole,
            format!("`{stmt}` changes the privileges of every later query on the connection, including those of other requests that reuse it: connect as the role, or `SET LOCAL ROLE` inside a transaction"),
            stmt.span(),
        ));
    }

    fn server_function(&mut self, name: &str, span: Span) {
        if SERVER_FUNCTIONS.contains(&name) {
            self.0.push((
                Rule::ServerAccess,
                format!("`{name}` reaches the server's files or other databases with the privileges of the database: do it in the application, which the database's privileges do not cover"),
                span,
            ));
        }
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
