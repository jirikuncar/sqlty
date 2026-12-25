use std::borrow::Cow;

use rustc_hash::FxHashMap;
use sqlparser::ast::{
    AlterColumnOperation, AlterTableOperation, ArrayElemTypeDef, ColumnDef, ColumnOption,
    CreateTable, DataType, Expr, Grant, GrantObjects, Grantee, GranteesType, Privileges, Statement,
    TableConstraint,
};

use super::super::{column_name, name, Raw};
use super::{Condition, Subject};
use crate::analyzer::ast::always_holds;

type Definitions<'s> = FxHashMap<String, Vec<(usize, &'s str)>>;

pub(super) struct Candidate<'s> {
    pub(super) subject: Subject,
    pub(super) words: Cow<'s, [String]>,
    pub(super) conditions: Vec<Condition>,
    data_type: Option<&'s DataType>,
    pub(super) definition: Option<Vec<(usize, &'s str)>>,
}

impl<'s> Candidate<'s> {
    fn new(subject: Subject, words: impl Into<Cow<'s, [String]>>) -> Candidate<'s> {
        Candidate {
            subject,
            words: words.into(),
            conditions: Vec::new(),
            data_type: None,
            definition: None,
        }
    }

    pub(super) fn key(&self) -> Option<&str> {
        let at = match self.subject {
            Subject::Column => 2,
            Subject::Statement | Subject::Check | Subject::Grant => 0,
        };
        self.words.get(at).map(String::as_str)
    }

    pub(super) fn type_text(&self) -> String {
        self.data_type.map(described).unwrap_or_default()
    }
}

pub(super) fn subjects<'s>(
    stmt: &Raw,
    parsed: Option<&'s Statement>,
    sql: &'s str,
    tokens: &'s [String],
) -> Vec<Candidate<'s>> {
    let mut found = vec![Candidate::new(Subject::Statement, tokens)];
    match parsed {
        Some(Statement::Grant(granted)) => found.push(grant(granted)),
        Some(Statement::CreateTable(create)) => table(stmt, create, sql, &mut found),
        Some(Statement::AlterTable(alter)) => {
            let mut definitions = definitions(stmt, sql);
            for op in &alter.operations {
                match op {
                    AlterTableOperation::AddColumn { column_def, .. } => {
                        found.push(column(column_def, false, &mut definitions));
                        found.extend(inline_checks(column_def));
                    }
                    AlterTableOperation::AlterColumn {
                        column_name,
                        op: AlterColumnOperation::SetDataType { data_type, .. },
                    } => found.push(typed(name(column_name), data_type)),
                    AlterTableOperation::AddConstraint { constraint, .. } => {
                        found.extend(check_of(constraint).map(check));
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    found
}

fn table<'s>(stmt: &Raw, create: &'s CreateTable, sql: &'s str, found: &mut Vec<Candidate<'s>>) {
    let mut definitions = match create.inherits.is_none() && create.partition_by.is_none() {
        true => definitions(stmt, sql),
        false => Definitions::default(),
    };
    let mut keys = Vec::new();
    let mut referencing = Vec::new();
    for constraint in &create.constraints {
        match constraint {
            TableConstraint::PrimaryKey(key) => keys.extend(&key.columns),
            TableConstraint::ForeignKey(key) => referencing.extend(key.columns.iter().map(name)),
            _ => {}
        }
    }
    let key = match keys.as_slice() {
        [key] => Some(column_name(&key.column.expr)),
        _ => None,
    }
    .filter(|key| !referencing.contains(key));
    for def in &create.columns {
        let keyed = key.as_ref() == Some(&name(&def.name));
        found.push(column(def, keyed, &mut definitions));
    }
    found.extend(create.columns.iter().flat_map(inline_checks));
    found.extend(create.constraints.iter().filter_map(check_of).map(check));
}

fn inline_checks<'s>(column: &'s ColumnDef) -> impl Iterator<Item = Candidate<'s>> {
    let options = column.options.iter();
    options.filter_map(|option| match &option.option {
        ColumnOption::Check(constraint) => Some(check(&constraint.expr)),
        _ => None,
    })
}

fn definitions<'s>(stmt: &Raw, sql: &'s str) -> Definitions<'s> {
    let mut found = Definitions::default();
    for (column, tokens) in stmt.column_definitions(sql) {
        found.entry(column).or_insert(tokens);
    }
    found
}

fn check_of(constraint: &TableConstraint) -> Option<&Expr> {
    match constraint {
        TableConstraint::Check(check) => Some(&check.expr),
        _ => None,
    }
}

fn check<'s>(expr: &Expr) -> Candidate<'s> {
    let words = ["check", "(", &expr.to_string(), ")"].map(str::to_string);
    let mut candidate = Candidate::new(Subject::Check, words.to_vec());
    if always_holds(expr, true) {
        candidate.conditions.push(Condition::AlwaysTrue);
    }
    candidate
}

fn grant<'s>(grant: &Grant) -> Candidate<'s> {
    let privileges = match &grant.privileges {
        Privileges::All { .. } => "all".to_string(),
        Privileges::Actions(_) => grant.privileges.to_string(),
    };
    let public = |grantee: &Grantee| grantee.grantee_type == GranteesType::Public;
    let roles = match grant.grantees.iter().any(public) {
        true => "public".to_string(),
        false => listed(&grant.grantees),
    };
    let mut words = vec!["grant".to_string(), privileges];
    if let Some(objects) = &grant.objects {
        let (kind, named): (&[&str], _) = match objects {
            GrantObjects::Tables(tables) => (&["table"], listed(tables)),
            GrantObjects::AllTablesInSchema { schemas } => {
                (&["all", "tables", "in", "schema"], listed(schemas))
            }
            _ => (&[], objects.to_string()),
        };
        words.push("on".to_string());
        words.extend(kind.iter().map(ToString::to_string));
        words.push(named);
    }
    words.extend(["to".to_string(), roles]);
    Candidate::new(Subject::Grant, words)
}

fn listed(items: &[impl ToString]) -> String {
    let items: Vec<String> = items.iter().map(ToString::to_string).collect();
    items.join(", ")
}

fn column<'s>(def: &'s ColumnDef, keyed: bool, definitions: &mut Definitions<'s>) -> Candidate<'s> {
    let column_name = name(&def.name);
    let definition = definitions.remove(&column_name);
    let mut candidate = typed(column_name, &def.data_type);
    candidate.definition = definition;
    let has =
        |wanted: fn(&ColumnOption) -> bool| def.options.iter().any(|option| wanted(&option.option));
    let primary = keyed || has(|option| matches!(option, ColumnOption::PrimaryKey(_)));
    let references = has(|option| matches!(option, ColumnOption::ForeignKey(_)));
    let array = matches!(def.data_type, DataType::Array(_));
    let identity = has(|option| {
        matches!(
            option,
            ColumnOption::Generated {
                generation_expr: None,
                ..
            }
        )
    });
    let holding = [
        (Condition::PrimaryKey, primary && !references && !array),
        (Condition::Identity, identity && !array),
        (Condition::Scalar, !array),
    ];
    let holding = holding.into_iter().filter(|(_, holds)| *holds);
    candidate.conditions = holding.map(|(condition, _)| condition).collect();
    candidate
}

fn typed(column: String, data_type: &DataType) -> Candidate<'_> {
    let bare = unqualified(element(data_type));
    let (base, modifier) = match bare.split_once('(') {
        Some((base, rest)) => {
            let (modifier, tail) = rest.rsplit_once(')').unwrap_or((rest, ""));
            (format!("{base}{tail}"), Some(modifier))
        }
        None => (bare.clone(), None),
    };
    let mut words = vec!["column".to_string(), column];
    words.extend(base.split_whitespace().map(str::to_string));
    words.extend(
        modifier
            .into_iter()
            .flat_map(|m| ["(", m, ")"].map(str::to_string)),
    );
    let mut candidate = Candidate::new(Subject::Column, words);
    candidate.data_type = Some(data_type);
    candidate
}

fn described(data_type: &DataType) -> String {
    let ty = element(data_type);
    let spelled = ty.to_string().to_lowercase();
    let whole = data_type.to_string().to_lowercase();
    whole.replacen(&spelled, &unqualified(ty), 1)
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
