use std::ops::Range;

use sqlparser::ast::{
    AlterTableOperation, BinaryOperator, ColumnOption, Expr, FunctionSecurity, GranteesType,
    Privileges, Statement, TableConstraint, Value,
};

use super::{Finding, Rule};

const PRIVILEGED: [&str; 4] = ["superuser", "bypassrls", "createrole", "replication"];

pub(super) fn judge(
    parsed: Option<&Statement>,
    tokens: &[String],
    span: &Range<usize>,
) -> Vec<Finding> {
    let mut found = Vec::new();
    let mut report = |rule: Rule, message: String| {
        found.push(Finding {
            rule,
            message,
            span: span.clone(),
            fix: Vec::new(),
        });
    };
    let words: Vec<&str> = tokens.iter().map(String::as_str).collect();
    if let ["create" | "alter", "role" | "user" | "group", _, options @ ..] = words.as_slice() {
        let granted: Vec<String> = options
            .iter()
            .filter(|option| PRIVILEGED.contains(*option))
            .map(|option| option.to_uppercase())
            .collect();
        if !granted.is_empty() {
            report(
                Rule::PrivilegedRole,
                format!(
                    "gives the role `{}`, which skip privileges or row-level security that guard the data: grant an application role only what it uses",
                    granted.join("`, `")
                ),
            );
        }
        let password = options
            .windows(2)
            .any(|pair| pair[0] == "password" && pair[1].starts_with('\''));
        if password {
            report(
                Rule::RolePassword,
                "a password in a schema file is in the repository and every copy of it: set it outside the migrations, with `\\password` or from a secret store".to_string(),
            );
        }
    }
    match parsed {
        Some(Statement::Grant(grant)) => {
            if grant
                .grantees
                .iter()
                .any(|grantee| grantee.grantee_type == GranteesType::Public)
            {
                report(
                    Rule::BroadGrant,
                    "grants to `PUBLIC`, every role of the cluster, present and future: grant to the role that needs it".to_string(),
                );
            } else if matches!(grant.privileges, Privileges::All { .. }) {
                report(
                    Rule::BroadGrant,
                    "`GRANT ALL` also gives `TRUNCATE`, `REFERENCES` and `TRIGGER`: grant only the privileges the role uses, such as `SELECT, INSERT, UPDATE`".to_string(),
                );
            }
        }
        Some(Statement::CreateFunction(function))
            if function.security == Some(FunctionSecurity::Definer)
                && !function
                    .set_params
                    .iter()
                    .any(|param| param.name.to_string().eq_ignore_ascii_case("search_path")) =>
        {
            report(
                Rule::SecurityDefinerSearchPath,
                format!(
                    "`{}` runs `SECURITY DEFINER` with the caller's `search_path`, so a caller who can create objects in a schema on it runs their own code as the owner: add `SET search_path = pg_catalog, pg_temp`",
                    function.name
                ),
            );
        }
        Some(Statement::CreateTable(create)) => {
            let column_checks = create.columns.iter().flat_map(|column| {
                column
                    .options
                    .iter()
                    .filter_map(|option| match &option.option {
                        ColumnOption::Check(check) => Some(&*check.expr),
                        _ => None,
                    })
            });
            let table_checks = create.constraints.iter().filter_map(check_of);
            for expr in column_checks.chain(table_checks) {
                constant_check(expr, &mut report);
            }
        }
        Some(Statement::AlterTable(alter)) => {
            for op in &alter.operations {
                if let AlterTableOperation::AddConstraint { constraint, .. } = op {
                    if let Some(expr) = check_of(constraint) {
                        constant_check(expr, &mut report);
                    }
                }
            }
        }
        _ => {}
    }
    found
}

fn check_of(constraint: &TableConstraint) -> Option<&Expr> {
    match constraint {
        TableConstraint::Check(check) => Some(&check.expr),
        _ => None,
    }
}

fn constant_check(expr: &Expr, report: &mut impl FnMut(Rule, String)) {
    if always_true(expr) {
        report(
            Rule::ConstantCheck,
            format!("`CHECK ({expr})` is true for every row, so it rejects nothing: drop the part that is always true"),
        );
    }
}

fn always_true(expr: &Expr) -> bool {
    match expr {
        Expr::Value(value) => value.value == Value::Boolean(true),
        Expr::Nested(inner) => always_true(inner),
        Expr::BinaryOp {
            left,
            op: BinaryOperator::Or,
            right,
        } => always_true(left) || always_true(right),
        Expr::BinaryOp {
            left,
            op: BinaryOperator::Eq,
            right,
        } => matches!(
            (&**left, &**right),
            (Expr::Value(a), Expr::Value(b)) if a.value == b.value && a.value != Value::Null
        ),
        _ => false,
    }
}
