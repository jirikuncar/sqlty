use std::borrow::Cow;
use std::fmt::{Display, Write as _};
use std::ops::Range;

use rustc_hash::FxHashMap;
use sqlparser::ast::{
    AlterColumnOperation, AlterTableOperation, ArrayElemTypeDef, ColumnDef, ColumnOption,
    CreateTable, DataType, Expr, Grant, GrantObjects, Grantee, GranteesType, Privileges, Statement,
    TableConstraint,
};

use super::{column_name, name, Finding, Raw};
use crate::analyzer::ast::always_holds;
use crate::rule_patterns::{matches, wanted, Candidate, Condition, Subject};

type Definitions<'s> = FxHashMap<String, Vec<(usize, &'s str)>>;

pub(super) fn judge(
    stmt: &Raw,
    parsed: Option<&Statement>,
    sql: &str,
    span: &Range<usize>,
    words: &[&str],
) -> Vec<Finding> {
    let mut judge = Judge {
        stmt,
        sql,
        span,
        definitions: None,
        found: Vec::new(),
    };
    if words
        .first()
        .is_some_and(|word| wanted(Subject::Statement, &word.to_ascii_lowercase()))
    {
        let words = words.iter().map(|&word| Cow::Borrowed(word)).collect();
        judge.report(&Candidate::new(Subject::Statement, words));
    }
    match parsed {
        Some(Statement::Grant(granted)) => judge.report(&grant(granted)),
        Some(Statement::CreateTable(create)) => judge.table(create),
        Some(Statement::AlterTable(alter)) => alter.operations.iter().for_each(|op| judge.op(op)),
        _ => {}
    }
    judge.found
}

struct Judge<'s> {
    stmt: &'s Raw<'s>,
    sql: &'s str,
    span: &'s Range<usize>,
    definitions: Option<Definitions<'s>>,
    found: Vec<Finding>,
}

impl Judge<'_> {
    fn report(&mut self, candidate: &Candidate) {
        for found in matches(candidate) {
            let fix = found.fix.and_then(|ty| self.retyped(candidate, ty));
            self.found.push(Finding {
                rule: found.rule,
                message: found.message,
                span: self.span.clone(),
                fix: fix.unwrap_or_default(),
            });
        }
    }

    fn table(&mut self, create: &CreateTable) {
        if create.inherits.is_some() || create.partition_by.is_some() {
            self.definitions = Some(Definitions::default());
        }
        let mut keys = Vec::new();
        let mut referencing = Vec::new();
        for constraint in &create.constraints {
            match constraint {
                TableConstraint::PrimaryKey(key) => keys.extend(&key.columns),
                TableConstraint::ForeignKey(key) => {
                    referencing.extend(key.columns.iter().map(name));
                }
                _ => {}
            }
        }
        let key = match keys.as_slice() {
            [key] => Some(column_name(&key.column.expr)),
            _ => None,
        }
        .filter(|key| !referencing.contains(key));
        for def in &create.columns {
            self.column(def, key.as_ref() == Some(&name(&def.name)));
        }
        for def in &create.columns {
            self.inline_checks(def);
        }
        for constraint in &create.constraints {
            self.constraint(constraint);
        }
    }

    fn op(&mut self, op: &AlterTableOperation) {
        match op {
            AlterTableOperation::AddColumn { column_def, .. } => {
                self.column(column_def, false);
                self.inline_checks(column_def);
            }
            AlterTableOperation::AlterColumn {
                column_name,
                op: AlterColumnOperation::SetDataType { data_type, .. },
            } => {
                if let Some(candidate) = typed(name(column_name), data_type) {
                    self.report(&candidate);
                }
            }
            AlterTableOperation::AddConstraint { constraint, .. } => self.constraint(constraint),
            _ => {}
        }
    }

    fn column(&mut self, def: &ColumnDef, keyed: bool) {
        if let Some(candidate) = typed(name(&def.name), &def.data_type) {
            self.report(&described(candidate, def, keyed));
        }
    }

    fn inline_checks(&mut self, column: &ColumnDef) {
        for option in &column.options {
            if let ColumnOption::Check(constraint) = &option.option {
                self.report(&check(&constraint.expr));
            }
        }
    }

    fn constraint(&mut self, constraint: &TableConstraint) {
        if let TableConstraint::Check(constraint) = constraint {
            self.report(&check(&constraint.expr));
        }
    }

    fn retyped(&mut self, candidate: &Candidate, ty: &str) -> Option<Vec<(Range<usize>, String)>> {
        let definitions = self
            .definitions
            .get_or_insert_with(|| definitions(self.stmt, self.sql));
        let definition = definitions.remove(&**candidate.words.get(1)?)?;
        let types = candidate.words.iter().skip(2);
        let base: Vec<&Cow<str>> = types.take_while(|word| *word != "(").collect();
        let end = |at: usize| definition.get(at).map(|(start, text)| start + text.len());
        let modified = definition.get(1).is_some_and(|(_, text)| *text == "(");
        let closing = definition.iter().position(|(_, text)| *text == ")");
        let kept = closing.filter(|_| modified).unwrap_or(0);
        let &(at, written) = definition
            .first()
            .filter(|(_, text)| base.first().is_some_and(|w| w.eq_ignore_ascii_case(text)))?;
        let ty = match written.bytes().any(|byte| byte.is_ascii_lowercase()) {
            true => ty.to_lowercase(),
            false => ty.to_string(),
        };
        let dropped = end(kept)?..end(kept + base.len() - 1)?;
        let mut fix = vec![(at..at + written.len(), ty)];
        fix.extend((!dropped.is_empty()).then(|| (dropped, String::new())));
        Some(fix)
    }
}

fn definitions<'s>(stmt: &Raw, sql: &'s str) -> Definitions<'s> {
    let mut found = Definitions::default();
    for (column, tokens) in stmt.column_definitions(sql) {
        found.entry(column).or_insert(tokens);
    }
    found
}

fn check(expr: &Expr) -> Candidate<'static> {
    let words = vec![
        "check".into(),
        "(".into(),
        expr.to_string().into(),
        ")".into(),
    ];
    Candidate::new(Subject::Check, words).when(Condition::AlwaysTrue, always_holds(expr, true))
}

fn grant(grant: &Grant) -> Candidate<'static> {
    let privileges = match &grant.privileges {
        Privileges::All { .. } => "all".into(),
        Privileges::Actions(_) => grant.privileges.to_string().into(),
    };
    let public = |grantee: &Grantee| grantee.grantee_type == GranteesType::Public;
    let roles = match grant.grantees.iter().any(public) {
        true => "public".into(),
        false => listed(&grant.grantees, ", ").into(),
    };
    let mut words = vec!["grant".into(), privileges];
    if let Some(objects) = &grant.objects {
        let (kind, named): (&[&'static str], _) = match objects {
            GrantObjects::Tables(tables) => (&["table"], listed(tables, ", ")),
            GrantObjects::AllTablesInSchema { schemas } => {
                (&["all", "tables", "in", "schema"], listed(schemas, ", "))
            }
            _ => (&[], objects.to_string()),
        };
        words.push("on".into());
        words.extend(kind.iter().map(|&word| Cow::Borrowed(word)));
        words.push(named.into());
    }
    words.extend(["to".into(), roles]);
    Candidate::new(Subject::Grant, words)
}

pub(super) fn listed(items: &[impl Display], separator: &str) -> String {
    let mut text = String::new();
    for item in items {
        if !text.is_empty() {
            text.push_str(separator);
        }
        let _ = write!(text, "{item}");
    }
    text
}

fn described<'s>(candidate: Candidate<'s>, def: &ColumnDef, keyed: bool) -> Candidate<'s> {
    let has =
        |wanted: fn(&ColumnOption) -> bool| def.options.iter().any(|option| wanted(&option.option));
    let primary = keyed || has(|option| matches!(option, ColumnOption::PrimaryKey(_)));
    let references = has(|option| matches!(option, ColumnOption::ForeignKey(_)));
    let scalar = !matches!(def.data_type, DataType::Array(_));
    let identity = has(|option| {
        matches!(
            option,
            ColumnOption::Generated {
                generation_expr: None,
                ..
            }
        )
    });
    candidate
        .when(Condition::PrimaryKey, primary && !references && scalar)
        .when(Condition::Identity, identity && scalar)
        .when(Condition::Scalar, scalar)
}

fn typed(column: String, data_type: &DataType) -> Option<Candidate<'static>> {
    let ty = element(data_type);
    let bare = unqualified(ty);
    let first = bare.split([' ', '(']).next()?;
    if !wanted(Subject::Column, first) {
        return None;
    }
    let (head, rest) = bare.split_once('(').unwrap_or((&bare, ""));
    let (modifier, tail) = rest.rsplit_once(')').unwrap_or((rest, ""));
    let owned = |word: &str| Cow::Owned(word.to_string());
    let mut words = vec!["column".into(), column.into()];
    words.extend(
        head.split_whitespace()
            .chain(tail.split_whitespace())
            .map(owned),
    );
    if !modifier.is_empty() {
        words.extend(["(", modifier, ")"].map(owned));
    }
    let data_type = match data_type {
        DataType::Array(_) => {
            let whole = data_type.to_string().to_lowercase();
            whole.replacen(&ty.to_string().to_lowercase(), &bare, 1)
        }
        _ => bare,
    };
    Some(Candidate {
        data_type,
        ..Candidate::new(Subject::Column, words)
    })
}

fn unqualified(ty: &DataType) -> String {
    let spelled = ty.to_string();
    match ty {
        DataType::Custom(custom, _) => {
            let last = custom.0.last().and_then(|part| part.as_ident());
            let modifier = spelled
                .strip_prefix(&custom.to_string())
                .unwrap_or_default();
            format!("{}{modifier}", last.map(name).unwrap_or_default())
        }
        _ => spelled.to_lowercase(),
    }
}

fn element(data_type: &DataType) -> &DataType {
    match data_type {
        DataType::Array(ArrayElemTypeDef::SquareBracket(inner, _)) => element(inner),
        _ => data_type,
    }
}
