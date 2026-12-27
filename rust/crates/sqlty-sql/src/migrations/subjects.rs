use std::borrow::Cow;
use std::fmt::{self, Write};
use std::ops::Range;

use rustc_hash::FxHashMap;
use sqlparser::ast::{
    AlterColumnOperation, AlterTableOperation, ArrayElemTypeDef, ColumnDef, ColumnOption,
    CreateTable, DataType, Expr, Grant, GrantObjects, Grantee, GranteeName, GranteesType, Ident,
    ObjectName, Privileges, Statement, TableConstraint,
};

use super::{column_name, name, Finding, Raw};
use crate::analyzer::ast::always_holds;
use crate::rule_patterns::{
    class, follow, given, listed, scan_statement, Candidate, Conditions, State, Word, ALWAYS_TRUE,
    IDENTITY, PRIMARY_KEY, SCALAR,
};

type Known = (&'static str, usize);

const OTHER: Known = ("", 0);
const ALL: Known = ("all", class("all"));
const GRANT: Known = ("grant", class("grant"));
const IN: Known = ("in", class("in"));
const ON: Known = ("on", class("on"));
const PUBLIC: Known = ("public", class("public"));
const SCHEMA: Known = ("schema", class("schema"));
const TABLE: Known = ("table", class("table"));
const TABLES: Known = ("tables", class("tables"));
const TO: Known = ("to", class("to"));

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
    let state = scan_statement(words.iter().copied());
    if state.matched(0) {
        let words = words.iter().map(|&word| Cow::Borrowed(word)).collect();
        judge.report(state, &Candidate::new(words, 0));
    }
    match parsed {
        Some(Statement::Grant(granted)) => judge.grant(granted),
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
    fn report(&mut self, state: &'static State, candidate: &Candidate) {
        for found in state.matches(candidate) {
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
            self.column(def, key.as_deref());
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
                self.column(column_def, None);
                self.inline_checks(column_def);
            }
            AlterTableOperation::AlterColumn {
                column_name,
                op: AlterColumnOperation::SetDataType { data_type, .. },
            } => {
                let state = type_state(data_type);
                if state.matched(0) {
                    self.typed(state, name(column_name), data_type, 0);
                }
            }
            AlterTableOperation::AddConstraint { constraint, .. } => self.constraint(constraint),
            _ => {}
        }
    }

    fn column(&mut self, def: &ColumnDef, key: Option<&str>) {
        let state = type_state(&def.data_type);
        if !state.matched(Conditions::MAX) {
            return;
        }
        let have = conditions(def, key);
        if state.matched(have) {
            self.typed(state, name(&def.name), &def.data_type, have);
        }
    }

    fn typed(
        &mut self,
        state: &'static State,
        column: String,
        data_type: &DataType,
        have: Conditions,
    ) {
        let ty = element(data_type);
        let bare = unqualified(ty);
        let (head, rest) = bare.split_once('(').unwrap_or((&bare, ""));
        let (modifier, tail) = rest.rsplit_once(')').unwrap_or((rest, ""));
        let mut words = vec!["column".into(), column.into()];
        let named = head.split(' ').chain(tail.split(' '));
        words.extend(named.filter(|word| !word.is_empty()).map(Cow::Borrowed));
        if !modifier.is_empty() {
            words.extend(["(", modifier, ")"].map(Cow::Borrowed));
        }
        let given = match data_type {
            DataType::Array(_) => {
                let whole = data_type.to_string().to_lowercase();
                let whole = whole.replacen(&ty.to_string().to_lowercase(), &bare, 1);
                whole.into()
            }
            _ => bare.as_str().into(),
        };
        self.report(state, &Candidate { words, have, given });
    }

    fn check(&mut self, expr: &Expr) {
        const CHECK: [usize; 4] = [class("check"), class("("), 0, class(")")];
        let state = follow(CHECK);
        let have = given(ALWAYS_TRUE, always_holds(expr, true));
        if state.matched(have) {
            let words = vec![
                "check".into(),
                "(".into(),
                expr.to_string().into(),
                ")".into(),
            ];
            self.report(state, &Candidate::new(words, have));
        }
    }

    fn grant(&mut self, grant: &Grant) {
        let all = matches!(grant.privileges, Privileges::All { .. });
        let public = grant.grantees.iter().any(is_public);
        let on = match &grant.objects {
            None => &[][..],
            Some(GrantObjects::Tables(_)) => &[ON, TABLE, OTHER],
            Some(GrantObjects::AllTablesInSchema { .. }) => &[ON, ALL, TABLES, IN, SCHEMA, OTHER],
            Some(_) => &[ON, OTHER],
        };
        let words = [GRANT, if all { ALL } else { OTHER }].into_iter();
        let words = words.chain(on.iter().copied());
        let words = words.chain([TO, if public { PUBLIC } else { OTHER }]);
        let state = follow(words.clone().map(|(_, class)| class));
        if state.matched(0) {
            let names = [
                (!all).then(|| grant.privileges.to_string()),
                grant.objects.as_ref().map(|objects| match objects {
                    GrantObjects::Tables(names) => listed(names, ", "),
                    GrantObjects::AllTablesInSchema { schemas } => listed(schemas, ", "),
                    _ => objects.to_string(),
                }),
                (!public).then(|| listed(&grant.grantees, ", ")),
            ];
            let mut names = names.into_iter().flatten().map(Cow::Owned);
            let words = words.map(|(word, _)| match word {
                "" => names.next().unwrap_or_default(),
                _ => word.into(),
            });
            self.report(state, &Candidate::new(words.collect(), 0));
        }
    }

    fn inline_checks(&mut self, column: &ColumnDef) {
        for option in &column.options {
            if let ColumnOption::Check(constraint) = &option.option {
                self.check(&constraint.expr);
            }
        }
    }

    fn constraint(&mut self, constraint: &TableConstraint) {
        if let TableConstraint::Check(constraint) = constraint {
            self.check(&constraint.expr);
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

fn is_public(grantee: &Grantee) -> bool {
    let quoted = |ident: &Ident| ident.quote_style.is_some() && ident.value == "public";
    let named = match &grantee.name {
        Some(GranteeName::ObjectName(name)) => name.0.last().and_then(|part| part.as_ident()),
        _ => None,
    };
    grantee.grantee_type == GranteesType::Public || named.is_some_and(quoted)
}

fn conditions(def: &ColumnDef, key: Option<&str>) -> Conditions {
    let has =
        |wanted: fn(&ColumnOption) -> bool| def.options.iter().any(|option| wanted(&option.option));
    if matches!(def.data_type, DataType::Array(_)) {
        return 0;
    }
    let primary = has(|option| matches!(option, ColumnOption::PrimaryKey(_)))
        || key.is_some_and(|key| key == name(&def.name));
    let references = has(|option| matches!(option, ColumnOption::ForeignKey(_)));
    let identity = has(|option| {
        matches!(
            option,
            ColumnOption::Generated {
                generation_expr: None,
                ..
            }
        )
    });
    SCALAR | given(PRIMARY_KEY, primary && !references) | given(IDENTITY, identity)
}

struct TypeWords {
    state: &'static State,
    word: Word,
    depth: usize,
    modified: bool,
}

impl TypeWords {
    fn end(&mut self) {
        let word = std::mem::take(&mut self.word);
        if self.depth == 0 && !word.is_empty() {
            self.state = self.state.after(word.class());
        }
    }
}

impl Write for TypeWords {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for byte in text.bytes() {
            match byte {
                b' ' => self.end(),
                b'(' => {
                    self.end();
                    self.depth += 1;
                    self.modified = true;
                }
                b')' => {
                    self.end();
                    self.depth = self.depth.saturating_sub(1);
                }
                _ => self.word.push(byte),
            }
        }
        match self.state.last() {
            true => Err(fmt::Error),
            false => Ok(()),
        }
    }
}

pub(crate) fn type_state(data_type: &DataType) -> &'static State {
    const NAMED: [usize; 2] = [class("column"), 0];
    const MODIFIED: [usize; 3] = [class("("), 0, class(")")];
    let mut words = TypeWords {
        state: follow(NAMED),
        word: Word::default(),
        depth: 0,
        modified: false,
    };
    match element(data_type) {
        DataType::Custom(custom, modifiers) => {
            words.state = words.state.after(class(custom_name(custom)));
            words.modified = !modifiers.is_empty();
        }
        ty => {
            let _ = write!(words, "{ty}");
            words.end();
        }
    }
    match words.modified {
        true => MODIFIED.into_iter().fold(words.state, State::after),
        false => words.state,
    }
}

fn is_catalog(schema: &Ident) -> bool {
    let folded = schema.quote_style.is_none() && schema.value.eq_ignore_ascii_case("pg_catalog");
    folded || schema.value == "pg_catalog"
}

fn custom_name(custom: &ObjectName) -> &str {
    let mut parts = custom.0.iter().filter_map(|part| part.as_ident());
    match (parts.next(), parts.next(), parts.next()) {
        (Some(only), None, _) => &only.value,
        (Some(schema), Some(ty), None) if is_catalog(schema) => &ty.value,
        _ => "",
    }
}

fn unqualified(ty: &DataType) -> String {
    let spelled = ty.to_string();
    let DataType::Custom(custom, _) = ty else {
        return spelled.to_lowercase();
    };
    let parts = custom.0.iter().filter_map(|part| part.as_ident()).map(name);
    let parts: Vec<String> = parts.skip_while(|part| part == "pg_catalog").collect();
    let modifier = spelled.strip_prefix(&custom.to_string());
    format!("{}{}", parts.join("."), modifier.unwrap_or_default())
}

fn element(data_type: &DataType) -> &DataType {
    match data_type {
        DataType::Array(ArrayElemTypeDef::SquareBracket(inner, _)) => element(inner),
        _ => data_type,
    }
}
