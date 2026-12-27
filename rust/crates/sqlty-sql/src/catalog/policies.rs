use std::borrow::Cow;
use std::fmt::Write;
use std::ops::{ControlFlow, Range};
use std::sync::Arc;

use rustc_hash::FxHashMap;

use sqlparser::ast::{
    visit_expressions, visit_expressions_mut, AlterPolicy, AlterPolicyOperation, BinaryOperator,
    CreatePolicy, CreatePolicyCommand, CreatePolicyType, Expr, Ident, Owner, SelectItem, SetExpr,
    Value,
};

use super::names::fold;
use super::{short_name, Catalog, Policy, Relation, Tenancy};
use crate::analyzer::ast::{always_holds, conjuncts, strip};
use crate::analyzer::SqlDialect;
use crate::finding::Finding;
use crate::rule_patterns::{class, follow, given, scan, Candidate, State, Word, PERMISSIVE, TRUE};

#[derive(Clone)]
pub(super) enum Change {
    Create(CreatePolicy),
    Alter(AlterPolicy),
    Drop(Ident),
    Unknown,
}

pub(super) fn apply(
    policies: &mut Vec<Policy>,
    change: &Change,
    dialect: SqlDialect,
    at: Range<usize>,
) {
    match change {
        Change::Create(create) => {
            let name = fold(&create.name, dialect);
            policies.retain(|policy| policy.name != name);
            policies.push(Policy {
                name,
                restrictive: create.policy_type == Some(CreatePolicyType::Restrictive),
                command: create
                    .command
                    .filter(|command| *command != CreatePolicyCommand::All),
                public: is_public(create.to.as_deref()),
                using: create.using.clone(),
                with_check: create.with_check.clone(),
                at,
            });
        }
        Change::Alter(alter) => {
            let name = fold(&alter.name, dialect);
            let Some(policy) = policies.iter_mut().find(|policy| policy.name == name) else {
                return;
            };
            policy.at = at;
            match &alter.operation {
                AlterPolicyOperation::Rename { new_name } => policy.name = fold(new_name, dialect),
                AlterPolicyOperation::Apply {
                    to,
                    using,
                    with_check,
                } => {
                    policy.public = to.as_ref().map_or(policy.public, |to| is_public(Some(to)));
                    policy.using = using.clone().or(policy.using.take());
                    policy.with_check = with_check.clone().or(policy.with_check.take());
                }
            }
        }
        Change::Drop(name) => {
            let name = fold(name, dialect);
            policies.retain(|policy| policy.name != name);
        }
        Change::Unknown => policies.push(Policy {
            name: String::new(),
            restrictive: false,
            command: None,
            public: true,
            using: None,
            with_check: None,
            at,
        }),
    }
}

fn is_public(to: Option<&[Owner]>) -> bool {
    to.is_none_or(|to| {
        to.iter()
            .any(|owner| matches!(owner, Owner::Ident(ident) if ident.value.eq_ignore_ascii_case("public")))
    })
}

pub(super) fn drop_column(policies: &mut Vec<Policy>, column: &str, dialect: SqlDialect) {
    policies.retain(|policy| {
        let reads = |expr: &Option<Expr>| {
            visit_expressions(expr, |expr| match last_ident(expr) {
                Some(ident) if fold(ident, dialect) == column => ControlFlow::Break(()),
                _ => ControlFlow::Continue(()),
            })
            .is_break()
        };
        !reads(&policy.using) && !reads(&policy.with_check)
    });
}

pub(super) fn rename_column(policies: &mut [Policy], old: &str, new: &str, dialect: SqlDialect) {
    for expr in policies
        .iter_mut()
        .flat_map(|policy| [&mut policy.using, &mut policy.with_check])
    {
        let _ = visit_expressions_mut(expr, |expr| {
            let ident = match expr {
                Expr::Identifier(ident) => Some(ident),
                Expr::CompoundIdentifier(parts) => parts.last_mut(),
                _ => None,
            };
            if let Some(ident) = ident.filter(|ident| fold(ident, dialect) == old) {
                *ident = Ident::with_quote('"', new);
            }
            ControlFlow::<()>::Continue(())
        });
    }
}

impl Policy {
    pub(super) fn session_columns<'c>(
        &self,
        columns: &'c [String],
        functions: &[String],
    ) -> impl Iterator<Item = &'c String> {
        let pinned: Vec<String> = [&self.using, &self.with_check]
            .into_iter()
            .flatten()
            .flat_map(|expr| pinned(expr, functions))
            .collect();
        columns.iter().filter(move |column| pinned.contains(column))
    }
}

pub(super) fn enforce(policies: &[Policy], keys: &[Vec<String>], functions: &[String]) -> bool {
    gaps(policies, keys, functions).is_empty()
}

pub(super) struct Gap<'p> {
    pub policy: &'p Policy,
    pub command: CreatePolicyCommand,
    /// Whether it is the rows the command writes that the policy does not pin.
    pub written: bool,
}

pub(super) fn gaps<'p>(
    policies: &'p [Policy],
    keys: &[Vec<String>],
    functions: &[String],
) -> Vec<Gap<'p>> {
    use CreatePolicyCommand::{Delete, Insert, Select, Update};
    let pins = |expr: Option<&Expr>| {
        let pinned = expr.map(|expr| pinned(expr, functions)).unwrap_or_default();
        keys.iter()
            .any(|key| key.iter().all(|column| pinned.contains(column)))
    };
    let gap = |policy: &Policy, command: CreatePolicyCommand| {
        let reads = !matches!(command, Insert) && !pins(policy.using.as_ref());
        let writes = matches!(command, Insert | Update)
            && !pins(policy.with_check.as_ref().or(policy.using.as_ref()));
        (reads || writes).then_some(!reads)
    };
    let mut found = Vec::new();
    for command in [Select, Insert, Update, Delete] {
        let applies: Vec<&Policy> = policies
            .iter()
            .filter(|policy| policy.command.is_none_or(|own| own == command))
            .collect();
        let restricted = applies
            .iter()
            .any(|policy| policy.restrictive && policy.public && gap(policy, command).is_none());
        if restricted {
            continue;
        }
        for policy in applies.into_iter().filter(|policy| !policy.restrictive) {
            if let Some(written) = gap(policy, command) {
                found.push(Gap {
                    policy,
                    command,
                    written,
                });
            }
        }
    }
    found
}

impl Policy {
    pub(super) fn name(&self) -> &str {
        &self.name
    }

    pub(super) fn checks(&self) -> bool {
        self.with_check.is_some()
    }

    pub(super) fn at(&self) -> Range<usize> {
        self.at.clone()
    }

    fn risks(&self, table: &str, clauses: [&'static State; 2], found: &mut Vec<Finding>) {
        let known = found.len();
        for (clause, expr) in clauses.into_iter().zip([&self.using, &self.with_check]) {
            let Some(expr) = expr else { continue };
            let state = after_names(clause, expr);
            let have =
                given(PERMISSIVE, !self.restrictive) | given(TRUE, always_holds(expr, false));
            if !state.matched(have) {
                continue;
            }
            let words = ["policy", &self.name, "on", table].map(Cow::Borrowed);
            for risk in state.matches(&Candidate::new(words.to_vec(), have)) {
                let reported = found
                    .iter()
                    .skip(known)
                    .any(|known| known.rule == risk.rule);
                if !reported {
                    found.push(Finding {
                        rule: risk.rule,
                        message: risk.message,
                        span: self.at(),
                        fix: Vec::new(),
                    });
                }
            }
        }
    }
}

fn quoted(text: &str) -> usize {
    let mut word = Word::default();
    let fits = ["'", text, "'"]
        .into_iter()
        .all(|part| word.write_str(part).is_ok());
    match fits && !text.bytes().any(|byte| byte.is_ascii_uppercase()) {
        true => word.class(),
        false => 0,
    }
}

fn after_names(state: &'static State, expr: &Expr) -> &'static State {
    let mut state = state;
    let _ = visit_expressions(expr, |expr| {
        match expr {
            Expr::Value(value) => match &value.value {
                Value::SingleQuotedString(text) if state.wakes("'") => {
                    state = state.after(quoted(text));
                }
                _ => {}
            },
            expr => state = scan(state, last_ident(expr).map(|ident| &*ident.value)),
        }
        match state.last() {
            true => ControlFlow::Break(()),
            false => ControlFlow::Continue(()),
        }
    });
    state
}

fn pinned(expr: &Expr, functions: &[String]) -> Vec<String> {
    conjuncts(expr)
        .into_iter()
        .filter_map(|term| match strip(term) {
            Expr::BinaryOp {
                left,
                op: BinaryOperator::Eq,
                right,
            } => match (column(left), column(right)) {
                (Some(column), None) if is_session(right, functions) => Some(column),
                (None, Some(column)) if is_session(left, functions) => Some(column),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn column(expr: &Expr) -> Option<String> {
    last_ident(uncast(expr)).map(|ident| fold(ident, SqlDialect::POSTGRES))
}

fn last_ident(expr: &Expr) -> Option<&Ident> {
    match expr {
        Expr::Identifier(ident) => Some(ident),
        Expr::CompoundIdentifier(parts) => parts.last(),
        _ => None,
    }
}

fn uncast(expr: &Expr) -> &Expr {
    match strip(expr) {
        Expr::Cast { expr, .. } => uncast(expr),
        expr => expr,
    }
}

fn is_session(expr: &Expr, functions: &[String]) -> bool {
    match uncast(expr) {
        Expr::Function(function) => {
            let name = function.name.to_string().to_lowercase();
            let short = name.rsplit('.').next().unwrap_or(&name);
            matches!(short, "current_setting" | "current_user" | "session_user")
                || functions.iter().any(|f| f.eq_ignore_ascii_case(&name))
        }
        Expr::Subquery(query) => match query.body.as_ref() {
            SetExpr::Select(select) if select.from.is_empty() && select.projection.len() == 1 => {
                matches!(&select.projection[0], SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. } if is_session(expr, functions))
            }
            _ => false,
        },
        _ => false,
    }
}

impl Catalog {
    pub(crate) fn tenant_keys(&self, name: &str) -> Option<&[Vec<String>]> {
        let key = self.table_id(name)?;
        self.tenants().get(key).map(Vec::as_slice)
    }

    fn tenants(&self) -> &FxHashMap<Arc<str>, Vec<Vec<String>>> {
        self.tenants.get_or_init(|| self.build_tenant_keys())
    }

    fn build_tenant_keys(&self) -> FxHashMap<Arc<str>, Vec<Vec<String>>> {
        let mut found = FxHashMap::default();
        let none = Tenancy::default();
        let tenancy = self.overrides.tenancy.as_ref().unwrap_or(&none);
        let tenant = self.table_id(&tenancy.table);
        let functions = &tenancy.session_functions;
        for (key, relation) in &self.relations {
            let Relation::Table(table) = relation else {
                continue;
            };
            if tenant.is_none() && table.policies.is_empty() && tenancy.columns.is_empty() {
                continue;
            }
            let own = short_name(key);
            let listed = |list: &[String], column: &str| {
                let column = column.to_lowercase();
                list.iter()
                    .any(|listed| listed.split_once('.') == Some((own.as_str(), column.as_str())))
            };
            let primary: Vec<String> = table
                .columns
                .iter()
                .filter(|column| column.primary_key)
                .map(|column| column.name.clone())
                .collect();
            let referencing = table
                .declared_foreign_keys
                .iter()
                .filter(|fk| Some(fk.table.as_str()) == tenant)
                .map(|fk| fk.columns.clone());
            let is_tenant = Some(&**key) == tenant;
            let referencing = referencing.filter(|_| !is_tenant);
            let own_key = (is_tenant && !primary.is_empty()).then_some(primary);
            let names: Vec<String> = table.columns.iter().map(|c| c.name.clone()).collect();
            let policed = (table.policies.iter())
                .flat_map(|policy| policy.session_columns(&names, functions))
                .map(|column| vec![column.clone()]);
            let mut keys: Vec<Vec<String>> = own_key
                .into_iter()
                .chain(referencing)
                .chain(policed)
                .filter(|columns| !columns.iter().any(|c| listed(&tenancy.exclude, c)))
                .collect();
            let added = table
                .columns
                .iter()
                .filter(|c| listed(&tenancy.columns, &c.name));
            keys.extend(added.map(|column| vec![column.name.clone()]));
            keys.sort();
            keys.dedup();
            let enforced = table.row_security
                && table.force_row_security
                && enforce(&table.policies, &keys, functions);
            if !keys.is_empty() && !enforced {
                found.insert(Arc::clone(key), keys);
            }
        }
        found
    }

    /// Why each tenant table with row-level security is not scoped by the database, at the
    /// statement that leaves it so: `tenant-policy` findings, sorted by position. The table's
    /// queries are judged by `tenant-scope` meanwhile.
    pub fn tenant_policies(&self) -> Vec<Finding> {
        let functions = self.overrides.tenancy.as_ref();
        let functions = functions.map_or(&[][..], |tenancy| &tenancy.session_functions);
        let mut found = Vec::new();
        for (key, relation) in &self.relations {
            let (Relation::Table(table), Some(keys)) = (relation, self.tenants().get(key)) else {
                continue;
            };
            if !table.row_security {
                continue;
            }
            let name = short_name(key);
            let finding = |span, message| Finding {
                rule: sqlty_rules::Rule::TenantPolicy,
                message,
                span,
                fix: Vec::new(),
            };
            if !table.force_row_security {
                found.push(finding(
                    table.row_security_at.clone(),
                    format!("`{name}` has row-level security without `FORCE ROW LEVEL SECURITY`, so its owner sees every tenant"),
                ));
            }
            let named: Vec<String> = keys
                .iter()
                .map(|key| format!("`{}`", key.join("`, `")))
                .collect();
            let named = named.join(" or ");
            let gaps = gaps(&table.policies, keys, functions);
            let mut policies: Vec<&Policy> = gaps.iter().map(|gap| gap.policy).collect();
            policies.sort_by_key(|policy| policy.at().start);
            policies.dedup_by(|a, b| std::ptr::eq(*a, *b));
            for policy in policies {
                let commands = |written: bool| {
                    let listed: Vec<String> = gaps
                        .iter()
                        .filter(|gap| std::ptr::eq(gap.policy, policy) && gap.written == written)
                        .map(|gap| gap.command.to_string())
                        .collect();
                    listed.join(", ")
                };
                let (read, written) = (commands(false), commands(true));
                let message = match (policy.name(), read.is_empty(), written.is_empty()) {
                    ("", ..) => format!("sqlty can't read this policy on `{name}`, so it counts as letting every tenant's rows through"),
                    (own, false, true) => format!(
                        "policy `{own}` on `{name}` does not filter {read} by {named}; compare it to the session in USING"
                    ),
                    (own, true, _) => format!(
                        "policy `{own}` on `{name}` does not check {named} on {written}; compare it to the session in WITH CHECK"
                    ),
                    (own, false, false) => {
                        let clauses = match policy.checks() {
                            true => "USING and WITH CHECK",
                            false => "USING",
                        };
                        format!("policy `{own}` on `{name}` does not filter {read} or check {written} by {named}; compare it to the session in {clauses}")
                    }
                };
                found.push(finding(policy.at(), message));
            }
        }
        found.sort_by_key(|finding| (finding.span.start, finding.message.clone()));
        found
    }

    /// Policies that let everyone through or trust what users can edit: `permissive-policy`
    /// and `user-editable-policy` findings, sorted by position.
    pub fn policy_risks(&self) -> Vec<Finding> {
        const NAMED: [usize; 4] = [class("policy"), 0, class("on"), 0];
        const USING: &[usize] = &[class("using"), class("("), 0, class(")")];
        const CHECK: &[usize] = &[class("with"), class("check"), class("("), 0, class(")")];
        let clauses = [USING, CHECK].map(|clause| follow(NAMED.iter().chain(clause).copied()));
        let mut found = Vec::new();
        let tables = self
            .relations
            .iter()
            .filter_map(|(key, relation)| match relation {
                Relation::Table(table) if !table.policies.is_empty() => {
                    Some((key, &table.policies))
                }
                _ => None,
            });
        for (key, policies) in tables {
            let name = short_name(key);
            for policy in policies.iter().filter(|policy| !policy.name.is_empty()) {
                policy.risks(&name, clauses, &mut found);
            }
        }
        found.sort_by(|a, b| (a.span.start, &a.message).cmp(&(b.span.start, &b.message)));
        found
    }

    pub(crate) fn is_tenant_table(&self, name: &str) -> bool {
        let tenancy = self.overrides.tenancy.as_ref();
        tenancy.is_some_and(|t| {
            self.table_id(name)
                .is_some_and(|key| Some(key) == self.table_id(&t.table))
        })
    }

    pub(crate) fn has_tenancy(&self) -> bool {
        !self.tenants().is_empty()
    }
}
