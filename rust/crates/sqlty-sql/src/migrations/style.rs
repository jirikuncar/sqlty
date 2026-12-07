use sqlparser::ast::{
    AlterColumnOperation, AlterTableOperation, ArrayElemTypeDef, ColumnDef, ColumnOption, DataType,
    Statement, TableConstraint, TimezoneInfo,
};

use std::ops::Range;

use super::{column_name, name, Finding, Raw, Rule, SERIAL};

type Fix = Vec<(Range<usize>, String)>;

type Tokens<'s> = [(usize, &'s str)];

const NARROW_INTEGERS: [(&str, u32); 5] = [
    ("smallint", 32_767),
    ("int2", 32_767),
    ("int", 2_147_483_647),
    ("integer", 2_147_483_647),
    ("int4", 2_147_483_647),
];

const REFUSED_REG_TYPES: [&str; 8] = [
    "regcollation",
    "regconfig",
    "regdictionary",
    "regnamespace",
    "regoper",
    "regoperator",
    "regproc",
    "regprocedure",
];

pub(super) fn judge(
    stmt: &Raw,
    parsed: Option<&Statement>,
    sql: &str,
    span: &Range<usize>,
    tokens: &[String],
) -> Vec<Finding> {
    let mut found = Vec::new();
    let mut report = |rule: Rule, message: String, fix: Fix| {
        found.push(Finding {
            rule,
            message,
            span: span.clone(),
            fix,
        });
    };
    let report = &mut report;
    let definitions = match parsed {
        Some(Statement::CreateTable(create))
            if create.inherits.is_none() && create.partition_by.is_none() =>
        {
            stmt.column_definitions(sql)
        }
        Some(Statement::AlterTable(_)) => stmt.column_definitions(sql),
        _ => Vec::new(),
    };
    let definition = |column: &str| {
        definitions
            .iter()
            .find(|(name, _)| name == column)
            .map_or(&[][..], |(_, tokens)| tokens.as_slice())
    };
    let words: Vec<&str> = tokens.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["create", "domain", ..] if words.contains(&"check") => report(
            Rule::DomainCheck,
            "changing the `CHECK` of a domain checks every column of every table that uses it: put the `CHECK` on the table".to_string(),
            Fix::new(),
        ),
        ["drop", kind @ ("schema" | "database"), ..] => report(
            Rule::DropSchemaOrDatabase,
            format!(
                "`DROP {}` deletes everything in it at once: run it as a separate, reviewed step, not in a migration",
                kind.to_uppercase()
            ),
            Fix::new(),
        ),
        _ => {}
    }
    match parsed {
        Some(Statement::CreateTable(create)) => {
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
                [column] => Some(column_name(&column.column.expr)),
                _ => None,
            };
            for column in &create.columns {
                let column_name = name(&column.name);
                let keyed =
                    key.as_ref() == Some(&column_name) && !referencing.contains(&column_name);
                judge_column(column, keyed, definition(&column_name), report);
            }
        }
        Some(Statement::AlterTable(alter)) => {
            for op in &alter.operations {
                match op {
                    AlterTableOperation::AddColumn { column_def, .. } => {
                        let tokens = definition(&name(&column_def.name));
                        judge_column(column_def, false, tokens, report);
                    }
                    AlterTableOperation::AlterColumn {
                        column_name,
                        op: AlterColumnOperation::SetDataType { data_type, .. },
                    } => judge_type(&name(column_name), data_type, &[], report),
                    _ => {}
                }
            }
        }
        _ => {}
    }
    found
}

fn judge_column(
    column: &ColumnDef,
    keyed: bool,
    tokens: &Tokens,
    report: &mut impl FnMut(Rule, String, Fix),
) {
    let column_name = name(&column.name);
    let ty = column.data_type.to_string().to_lowercase();
    let identity = column.options.iter().any(|option| {
        matches!(
            option.option,
            ColumnOption::Generated {
                generation_expr: None,
                ..
            }
        )
    });
    let has = |wanted: fn(&ColumnOption) -> bool| {
        column.options.iter().any(|option| wanted(&option.option))
    };
    let primary = (keyed || has(|option| matches!(option, ColumnOption::PrimaryKey(_))))
        && !has(|option| matches!(option, ColumnOption::ForeignKey(_)));
    let narrow = NARROW_INTEGERS
        .iter()
        .find(|(narrow, _)| *narrow == ty)
        .filter(|_| primary || identity);
    if SERIAL.contains(&ty.as_str()) {
        report(
            Rule::PreferIdentity,
            format!(
                "`{column_name}` is `{ty}`, whose sequence needs grants of its own and is shared by `CREATE TABLE ... LIKE` copies: declare it `BIGINT GENERATED ALWAYS AS IDENTITY` (PostgreSQL 10 or later)"
            ),
            identity_fix(tokens),
        );
    } else if let Some((_, max)) = narrow {
        report(
            Rule::PreferIdentity,
            format!(
                "{} `{column_name}` is `{ty}`, which runs out at {max}: declare it `BIGINT GENERATED ALWAYS AS IDENTITY` (PostgreSQL 10 or later)",
                if primary { "key" } else { "identity" }
            ),
            Fix::new(),
        );
    }
    judge_type(&column_name, &column.data_type, tokens, report);
}

fn judge_type(
    column: &str,
    data_type: &DataType,
    tokens: &Tokens,
    report: &mut impl FnMut(Rule, String, Fix),
) {
    match element(data_type) {
        DataType::Varchar(Some(_)) | DataType::CharacterVarying(Some(_)) => report(
            Rule::PreferText,
            format!(
                "`{column}` is `{}`: raising the limit later changes the column type; declare it `TEXT` with a `CHECK (char_length({column}) <= n)`",
                data_type.to_string().to_lowercase()
            ),
            Fix::new(),
        ),
        DataType::Timestamp(_, TimezoneInfo::None | TimezoneInfo::WithoutTimeZone) => report(
            Rule::PreferTimestamptz,
            format!(
                "`{column}` is `{}`, a time without its zone that each session reads in its own: declare it `TIMESTAMPTZ`",
                data_type.to_string().to_lowercase()
            ),
            timestamptz_fix(tokens),
        ),
        DataType::Custom(ty, _) => {
            let ty = ty
                .0
                .last()
                .and_then(|part| part.as_ident())
                .map(name)
                .unwrap_or_default();
            if REFUSED_REG_TYPES.contains(&ty.as_str()) {
                report(
                    Rule::RegTypeColumn,
                    format!(
                        "`{column}` is `{ty}`, whose stored OIDs `pg_upgrade` cannot carry over, so it refuses the database: store an `oid` or the object's name"
                    ),
                    Fix::new(),
                );
            }
        }
        _ => {}
    }
}

fn element(data_type: &DataType) -> &DataType {
    match data_type {
        DataType::Array(ArrayElemTypeDef::SquareBracket(inner, _)) => element(inner),
        _ => data_type,
    }
}

fn cased(original: &str, upper: &str) -> String {
    match original.bytes().any(|byte| byte.is_ascii_lowercase()) {
        true => upper.to_lowercase(),
        false => upper.to_string(),
    }
}

fn identity_fix(tokens: &Tokens) -> Fix {
    match tokens.first() {
        Some(&(at, ty)) if SERIAL.contains(&ty.to_lowercase().as_str()) => {
            let identity = cased(ty, "BIGINT GENERATED BY DEFAULT AS IDENTITY");
            vec![(at..at + ty.len(), identity)]
        }
        _ => Fix::new(),
    }
}

fn timestamptz_fix(tokens: &Tokens) -> Fix {
    let Some(&(at, ty)) = tokens
        .first()
        .filter(|(_, ty)| ty.eq_ignore_ascii_case("timestamp"))
    else {
        return Fix::new();
    };
    let mut fix = vec![(at..at + ty.len(), cased(ty, "TIMESTAMPTZ"))];
    let mut last = 0;
    if tokens.get(1).is_some_and(|(_, text)| *text == "(") {
        last = tokens
            .iter()
            .position(|(_, text)| *text == ")")
            .unwrap_or(0);
    }
    let without = ["without", "time", "zone"];
    let follows = without.iter().enumerate().all(|(i, word)| {
        tokens
            .get(last + 1 + i)
            .is_some_and(|(_, text)| text.eq_ignore_ascii_case(word))
    });
    if follows {
        let (end, text) = tokens[last];
        let (zone, word) = tokens[last + 3];
        fix.push((end + text.len()..zone + word.len(), String::new()));
    }
    fix
}
