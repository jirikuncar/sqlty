//! The inference rule compiler: `rules/**/*.inference.toml` to Rust source. `build.rs`
//! runs it; `tests/inference_compiler.rs` tests it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde::Deserialize;

/// The dialects a rule may name, as `SqlDialect` spells them in Rust.
const DIALECTS: [(&str, &str); 5] = [
    ("postgres", "SqlDialect::Postgres"),
    ("mysql", "SqlDialect::MySql"),
    ("sqlite", "SqlDialect::Sqlite"),
    ("clickhouse", "SqlDialect::ClickHouse"),
    ("duckdb", "SqlDialect::Other(\"duckdb\")"),
];

/// The PostgreSQL extensions a rule may require, which `CREATE EXTENSION` adds to a schema.
const PG_EXTENSIONS: [&str; 7] = [
    "hstore",
    "pg_trgm",
    "fuzzystrmatch",
    "pgcrypto",
    "ltree",
    "intarray",
    "vector",
];

/// The directory of the extensions' rules, tried before the other PostgreSQL rules.
const EXTENSIONS_DIR: &str = "rules/postgres/extensions/";

/// The dialects a `reference` may cite the documentation of, in the order they are shown.
const DOCUMENTED: [&str; 5] = ["postgres", "mysql", "sqlite", "duckdb", "clickhouse"];

/// Canonical SQL types the analyzer gives operands, which `left` and `right` may name.
/// `ARRAY` is any array, `ARRAY<INT>` an integer array (which also matches `ARRAY`).
const SQL_TYPES: [&str; 97] = [
    "UDECIMAL",
    "UTINYINT",
    "USMALLINT",
    "UMEDIUMINT",
    "UINT",
    "UBIGINT",
    "UDOUBLE",
    "SMALLINT",
    "TINYINT",
    "MEDIUMINT",
    "INT",
    "BIGINT",
    "INT128",
    "UINT128",
    "DECIMAL",
    "NUMERIC",
    "REAL",
    "FLOAT",
    "DOUBLE",
    "TEXT",
    "VARCHAR",
    "CHAR",
    "BOOLEAN",
    "DATE",
    "TIME",
    "TIMETZ",
    "TIMESTAMP",
    "TIMESTAMPTZ",
    "DATETIME",
    "INTERVAL",
    "JSON",
    "JSONB",
    "UUID",
    "BYTEA",
    "BLOB",
    "VARBINARY",
    "BINARY",
    "INET",
    "CIDR",
    "MACADDR",
    "HSTORE",
    "LTREE",
    "LQUERY",
    "VECTOR",
    "HALFVEC",
    "SPARSEVEC",
    "TSVECTOR",
    "TSQUERY",
    "PATH",
    "LSEG",
    "XID",
    "NAME",
    "REGTYPE",
    "RECORD",
    "MONEY",
    "INT4RANGE",
    "INT8RANGE",
    "NUMRANGE",
    "DATERANGE",
    "TSRANGE",
    "TSTZRANGE",
    "INT4MULTIRANGE",
    "INT8MULTIRANGE",
    "NUMMULTIRANGE",
    "DATEMULTIRANGE",
    "TSMULTIRANGE",
    "TSTZMULTIRANGE",
    "OID",
    "XML",
    "ACLITEM",
    "POINT",
    "LINE",
    "BOX",
    "CIRCLE",
    "POLYGON",
    "GEOMETRY",
    "MACADDR8",
    "PG_LSN",
    "PG_SNAPSHOT",
    "TXID_SNAPSHOT",
    "XID8",
    "REGCONFIG",
    "REGCLASS",
    "REGCOLLATION",
    "REGNAMESPACE",
    "REGOPER",
    "REGOPERATOR",
    "REGPROC",
    "REGPROCEDURE",
    "REGROLE",
    "BIT",
    "VARBIT",
    "YEAR",
    "ENUM",
    "SET",
    "ARRAY",
    "ARRAY<INT>",
];

/// Named sets of SQL types, `@name` in `left` and `right`.
const CLASSES: [(&str, &[&str]); 11] = [
    (
        "@integer",
        &["SMALLINT", "TINYINT", "MEDIUMINT", "INT", "BIGINT"],
    ),
    (
        "@numeric",
        &[
            "SMALLINT",
            "TINYINT",
            "MEDIUMINT",
            "INT",
            "BIGINT",
            "DECIMAL",
            "NUMERIC",
            "REAL",
            "FLOAT",
            "DOUBLE",
        ],
    ),
    (
        "@unsigned",
        &["UTINYINT", "USMALLINT", "UMEDIUMINT", "UINT", "UBIGINT"],
    ),
    ("@text", &["TEXT", "VARCHAR", "CHAR"]),
    (
        "@temporal",
        &["DATE", "TIME", "DATETIME", "TIMESTAMP", "TIMESTAMPTZ"],
    ),
    ("@json", &["JSON", "JSONB"]),
    ("@address", &["INET", "CIDR"]),
    ("@array", &["ARRAY"]),
    ("@binary", &["BYTEA", "BLOB", "VARBINARY", "BINARY"]),
    (
        "@range",
        &[
            "INT4RANGE",
            "INT8RANGE",
            "NUMRANGE",
            "DATERANGE",
            "TSRANGE",
            "TSTZRANGE",
        ],
    ),
    (
        "@multirange",
        &[
            "INT4MULTIRANGE",
            "INT8MULTIRANGE",
            "NUMMULTIRANGE",
            "DATEMULTIRANGE",
            "TSMULTIRANGE",
            "TSTZMULTIRANGE",
        ],
    ),
];

/// Result types other than a SQL type name.
const RESULTS: [(&str, &str); 8] = [
    ("@any", "RuleType::Any"),
    ("@unknown", "RuleType::Unknown"),
    ("@left", "RuleType::Left"),
    ("@right", "RuleType::Right"),
    ("@common", "RuleType::Common"),
    ("@promote", "RuleType::Promote"),
    ("@promote-decimal", "RuleType::PromoteToDecimal"),
    ("@promote-left", "RuleType::PromoteLeft"),
];

/// How a rule's result can be NULL.
const NULLABILITIES: [(&str, &str); 5] = [
    ("operands", "RuleNullability::Operands"),
    ("nullable", "RuleNullability::Nullable"),
    ("non-null", "RuleNullability::NonNull"),
    ("short-circuit", "RuleNullability::ShortCircuit"),
    ("nonzero-divisor", "RuleNullability::NonzeroDivisor"),
];

/// Result types of a function rule other than a SQL type name, as `FunctionType` spells
/// them; `(k)` takes an argument position, `{}` in the path. `@argument-as <TYPE>` keeps the
/// first argument's Python type and values under another SQL type.
const FUNCTION_RESULTS: [(&str, &str); 28] = [
    ("@any", "FunctionType::Any"),
    ("@unknown", "FunctionType::Unknown"),
    ("@code", "FunctionType::Code"),
    ("@argument", "FunctionType::Argument(0)"),
    ("@argument(k)", "FunctionType::Argument({})"),
    ("@void", "FunctionType::Returns(Returns::Void)"),
    (
        "@argument-type(k)",
        "FunctionType::Returns(Returns::Arg({}))",
    ),
    ("@same(k)", "FunctionType::Returns(Returns::Same({}))"),
    ("@element(k)", "FunctionType::Returns(Returns::Elem({}))"),
    ("@array(k)", "FunctionType::Returns(Returns::ArrayOf({}))"),
    ("@first-known", "FunctionType::Returns(Returns::FirstKnown)"),
    (
        "@first-known(k)",
        "FunctionType::Returns(Returns::Branches({}))",
    ),
    (
        "@str-to-date(k)",
        "FunctionType::Returns(Returns::StrToDate({}))",
    ),
    ("@bound", "FunctionType::Returns(Returns::Bound)"),
    ("@mean", "FunctionType::Returns(Returns::Mean)"),
    ("@real", "FunctionType::Returns(Returns::Real)"),
    ("@scaled", "FunctionType::Returns(Returns::Scaled)"),
    ("@trunc(k)", "FunctionType::Returns(Returns::Trunc({}))"),
    ("@date-add", "FunctionType::Returns(Returns::DateAdd)"),
    (
        "@timestamp-add",
        "FunctionType::Returns(Returns::TimestampAdd)",
    ),
    ("@integral", "FunctionType::Returns(Returns::Integral)"),
    ("@at-zone(k)", "FunctionType::Returns(Returns::AtZone({}))"),
    ("@series", "FunctionType::Returns(Returns::Series)"),
    ("@text(k)", "FunctionType::Returns(Returns::Text({}))"),
    ("@random", "FunctionType::Returns(Returns::Random)"),
    (
        "@date-part(k)",
        "FunctionType::Returns(Returns::DatePart({}))",
    ),
    ("@range(k)", "FunctionType::Returns(Returns::Range({}))"),
    (
        "@multirange(k)",
        "FunctionType::Returns(Returns::Multirange({}))",
    ),
];

/// The Rust path of a function rule's result, when `result` names one: a SQL type, a type of
/// [`FUNCTION_RESULTS`] or `@argument-as <TYPE>`.
fn function_result(result: &str) -> Option<String> {
    if let Some(sql) = result.strip_prefix("@argument-as ") {
        return is_sql_type(sql).then(|| format!("FunctionType::ArgumentAs({sql:?})"));
    }
    if is_parameter_type(result) {
        return Some(format!("FunctionType::Sql({result:?})"));
    }
    positional(&FUNCTION_RESULTS, result)
}

/// The Rust path `table` gives `value`, with a `(k)` position filled in.
fn positional(table: &[(&str, &str)], value: &str) -> Option<String> {
    let (name, position) = match value.strip_suffix(')').and_then(|r| r.split_once('(')) {
        Some((name, k)) if !k.is_empty() && k.chars().all(|c| c.is_ascii_digit()) => {
            (format!("{name}(k)"), Some(k))
        }
        _ => (value.to_string(), None),
    };
    let (_, path) = table.iter().find(|(known, _)| *known == name)?;
    Some(match position {
        Some(k) => path.replace("{}", k),
        None => (*path).to_string(),
    })
}

/// How a function rule's result can be NULL.
const FUNCTION_NULLABILITIES: [(&str, &str); 7] = [
    ("non-null", "FunctionNullability::NonNull"),
    ("nullable", "FunctionNullability::Nullable"),
    ("aggregate", "FunctionNullability::Aggregate"),
    ("strict", "FunctionNullability::Strict"),
    ("all-arguments", "FunctionNullability::AllArguments"),
    ("leading(k)", "FunctionNullability::Leading({})"),
    ("code", "FunctionNullability::Code"),
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleFile {
    #[serde(default)]
    rule: Vec<RuleDef>,
    #[serde(default)]
    function: Vec<FunctionDef>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FunctionDef {
    id: String,
    reference: BTreeMap<String, String>,
    reasoning: String,
    #[serde(default)]
    function: Option<String>,
    #[serde(default)]
    functions: Vec<String>,
    #[serde(default)]
    dialects: Vec<String>,
    #[serde(default)]
    argument: Vec<String>,
    /// The types of the first two arguments; an empty list admits any.
    #[serde(default)]
    arguments: Vec<Vec<String>>,
    /// Types one argument at least, at any position, must have.
    #[serde(default, rename = "any-argument")]
    any_argument: Vec<String>,
    /// The first and last position `any-argument` reads, counting from 0; all by default.
    #[serde(default, rename = "any-positions")]
    any_positions: Vec<usize>,
    #[serde(rename = "type")]
    result: String,
    nullability: String,
    #[serde(default)]
    shadows: Vec<String>,
    #[serde(default)]
    extension: Option<String>,
}

impl FunctionDef {
    /// The rule, with the first argument's types as `left` and the second's as `right`.
    fn into_rule(self, file: &str) -> Result<RuleDef, String> {
        if !self.argument.is_empty() && !self.arguments.is_empty() {
            return Err(format!(
                "rule {} ({file}): give `argument` or `arguments`, not both",
                self.id
            ));
        }
        let any_to = match self.any_positions[..] {
            [] => usize::MAX,
            [_] if !self.any_argument.is_empty() => usize::MAX,
            [first, last] if !self.any_argument.is_empty() && first <= last => last + 1,
            _ => {
                return Err(format!(
                    "rule {} ({file}): `any-positions` is a first and an optional last \
                     position of `any-argument`",
                    self.id
                ));
            }
        };
        if self.arguments.len() > 2 {
            return Err(format!(
                "rule {} ({file}): `arguments` reads the first two arguments only",
                self.id
            ));
        }
        let mut arguments = self.arguments.into_iter();
        let left = arguments.next().unwrap_or(self.argument);
        Ok(RuleDef {
            id: self.id,
            reference: self.reference,
            reasoning: self.reasoning,
            operator: self.function,
            operators: self.functions,
            dialects: self.dialects,
            left,
            right: arguments.next().unwrap_or_default(),
            any: self.any_argument,
            any_from: self.any_positions.first().copied().unwrap_or(0),
            any_to,
            result: self.result,
            nullability: self.nullability,
            shadows: self.shadows,
            extension: self.extension,
            left_parameter: None,
            right_parameter: None,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleDef {
    id: String,
    reference: BTreeMap<String, String>,
    reasoning: String,
    #[serde(default)]
    operator: Option<String>,
    #[serde(default)]
    operators: Vec<String>,
    #[serde(default)]
    dialects: Vec<String>,
    #[serde(default)]
    left: Vec<String>,
    #[serde(default)]
    right: Vec<String>,
    /// A function rule's `any-argument`.
    #[serde(skip)]
    any: Vec<String>,
    /// The positions `any` reads, from `any_from` up to before `any_to`.
    #[serde(skip)]
    any_from: usize,
    #[serde(skip)]
    any_to: usize,
    #[serde(rename = "type")]
    result: String,
    #[serde(default = "operands")]
    nullability: String,
    /// Ids of later rules of the same tier this one takes precedence over where both match.
    #[serde(default)]
    shadows: Vec<String>,
    /// The PostgreSQL extension that defines the function or operator.
    #[serde(default)]
    extension: Option<String>,
    /// The SQL type a placeholder on the left gets when the right operand matches `right`.
    #[serde(default, rename = "left-parameter")]
    left_parameter: Option<String>,
    /// The SQL type a placeholder on the right gets when the left operand matches `left`.
    #[serde(default, rename = "right-parameter")]
    right_parameter: Option<String>,
}

fn operands() -> String {
    "operands".to_string()
}

/// An operand predicate: SQL types, and whether any typed operand is admitted (`@known`);
/// `None` admits any operand, typed or not.
#[derive(Clone, PartialEq, Eq)]
struct Pred {
    types: BTreeSet<&'static str>,
    known: bool,
}

type Types = Option<Pred>;

/// A rule as read, with where it came from and its order.
struct Rule {
    def: RuleDef,
    /// A function rule (`[[function]]`), whose operators are function names.
    function: bool,
    file: String,
    /// 0 for a dialect directory, 1 for `common/`: dialect rules are tried first.
    tier: u8,
    operators: Vec<String>,
    dialects: Vec<&'static str>,
    left: Types,
    right: Types,
    any: Types,
    /// The bit of the extension the rule requires; 0 for none.
    extension: u32,
}

impl Rule {
    fn outcome(&self) -> (&str, &str, Option<&str>, Option<&str>) {
        (
            &self.def.result,
            &self.def.nullability,
            self.def.left_parameter.as_deref(),
            self.def.right_parameter.as_deref(),
        )
    }
}

/// The Rust source of the rules in `files`, `(path, contents)` pairs with paths relative to
/// the crate (`rules/postgres/json.inference.toml`); a rule in a `common/` directory applies
/// to every dialect. `rules/dialects.toml` names the dialects that read others' rules.
/// Errors name the rule and its file.
pub fn compile(files: &[(String, String)]) -> Result<String, String> {
    let (extension_files, mut sorted): (Vec<_>, Vec<_>) = files
        .iter()
        .partition(|(file, _)| file.ends_with(DIALECTS_FILE));
    let extensions = match extension_files.first() {
        Some((_, text)) => extensions(text)?,
        None => Vec::new(),
    };
    sorted.sort();
    let mut rules: Vec<Rule> = Vec::new();
    for (file, text) in sorted {
        let parsed: RuleFile = toml::from_str(text).map_err(|e| format!("{file}: {e}"))?;
        let tier = u8::from(file.contains("/common/"));
        let defs = parsed
            .rule
            .into_iter()
            .map(|def| (def, false))
            .map(Ok)
            .chain(
                parsed
                    .function
                    .into_iter()
                    .map(|def| def.into_rule(file).map(|def| (def, true))),
            );
        for def in defs {
            let (def, function) = def?;
            let rule = check(def, function, file, tier)?;
            if let Some(other) = rules.iter().find(|r| r.def.id == rule.def.id) {
                return Err(format!(
                    "rule {} ({file}): duplicate id, also in {}",
                    rule.def.id, other.file
                ));
            }
            rules.push(rule);
        }
    }
    for rule in &rules {
        if let Some(id) = rule
            .def
            .shadows
            .iter()
            .find(|id| !rules.iter().any(|r| &r.def.id == *id))
        {
            return Err(format!(
                "rule {} ({}): `shadows` names unknown rule {id}",
                rule.def.id, rule.file
            ));
        }
    }
    // An extension's rules come before the dialect's own, which they refine.
    rules.sort_by_key(|rule| (rule.tier, !rule.file.contains(EXTENSIONS_DIR)));
    check_overlaps(&rules)?;
    check_inherited(&rules)?;
    Ok(generate(&rules, &extensions))
}

const DIALECTS_FILE: &str = "rules/dialects.toml";

/// A dialect of `rules/dialects.toml`, with no rules of its own, that reads the rules of the
/// dialects it `extends`: a function or operator takes the rules of the first that has any.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExtensionDef {
    extends: Vec<String>,
    reasoning: String,
}

/// A dialect's `SqlDialect` path and the paths of the dialects it extends, in order.
type Extension = (String, Vec<&'static str>);

fn extensions(text: &str) -> Result<Vec<Extension>, String> {
    let parsed: BTreeMap<String, ExtensionDef> =
        toml::from_str(text).map_err(|e| format!("{DIALECTS_FILE}: {e}"))?;
    parsed
        .into_iter()
        .map(|(name, def)| {
            let fail = |message: &str| Err(format!("{DIALECTS_FILE}: [{name}] {message}"));
            if DIALECTS.iter().any(|(known, _)| *known == name) {
                return fail("has rules of its own, so it extends no dialect");
            }
            if name.is_empty() || !name.bytes().all(|b| b.is_ascii_lowercase()) {
                return fail("is not a lower-case dialect name");
            }
            if def.reasoning.trim().is_empty() || def.extends.is_empty() {
                return fail("`extends` and `reasoning` must not be empty");
            }
            let mut extends = Vec::new();
            for dialect in &def.extends {
                match DIALECTS.iter().find(|(known, _)| known == dialect) {
                    Some((_, path)) => extends.push(*path),
                    None => return fail(&format!("extends unknown dialect {dialect:?}")),
                }
            }
            Ok((format!("SqlDialect::Other({name:?})"), extends))
        })
        .collect()
}

/// A rule's `reference` as Rust: every citation joined, and each one by its dialect.
fn references(cited: &BTreeMap<String, String>) -> String {
    let by_dialect: Vec<(&str, &str)> = DOCUMENTED
        .iter()
        .filter_map(|dialect| Some((*dialect, cited.get(*dialect)?.trim())))
        .collect();
    let all: Vec<&str> = by_dialect.iter().map(|(_, text)| *text).collect();
    let each: Vec<String> = by_dialect
        .iter()
        .map(|(dialect, text)| {
            let rust = DIALECTS.iter().find(|(name, _)| name == dialect).unwrap().1;
            format!("({rust}, {text:?})")
        })
        .collect();
    format!(
        "References {{ all: {:?}, each: &[{}] }}",
        all.join("; "),
        each.join(", ")
    )
}

/// The dialects `rule` applies to for the function or operator `name`: its own, and each
/// dialect whose first extended dialect with a rule for `name` is one of them.
fn applies_to(name: &str, rule: &Rule, rules: &[&Rule], extensions: &[Extension]) -> String {
    let mut dialects: Vec<&str> = rule.dialects.clone();
    for (dialect, extends) in extensions {
        let first = extends.iter().find(|extended| {
            rules.iter().any(|other| {
                other.dialects.contains(extended) && other.operators.iter().any(|n| n == name)
            })
        });
        if first.is_some_and(|extended| rule.dialects.contains(extended)) {
            dialects.push(dialect);
        }
    }
    dialects.join(", ")
}

/// Validate one rule: everything it names must exist.
fn check(def: RuleDef, function: bool, file: &str, tier: u8) -> Result<Rule, String> {
    let fail = |message: String| Err(format!("rule {} ({file}): {message}", def.id));
    if def.id.trim().is_empty() {
        return Err(format!("{file}: a rule has an empty id"));
    }
    if def.reference.values().any(|text| text.trim().is_empty())
        || def.reference.is_empty()
        || def.reasoning.trim().is_empty()
    {
        return fail("`reference` and `reasoning` must not be empty".to_string());
    }
    if let Some(dialect) = def
        .reference
        .keys()
        .find(|d| !DOCUMENTED.contains(&d.as_str()))
    {
        return fail(format!(
            "`reference.{dialect}`: cite one of {}",
            DOCUMENTED.join(", ")
        ));
    }
    let operators: Vec<String> = def.operator.iter().chain(&def.operators).cloned().collect();
    let (one, many) = if function {
        ("function", "functions")
    } else {
        ("operator", "operators")
    };
    if operators.is_empty() || (def.operator.is_some() && !def.operators.is_empty()) {
        return fail(format!("give `{one}` or `{many}`, not both"));
    }
    if function {
        let named = |name: &&String| {
            !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        };
        if let Some(name) = operators.iter().find(|name| !named(name)) {
            return fail(format!("function {name:?} is not an upper-case name"));
        }
    } else if let Some(name) = operators.iter().find(|name| !is_operator(name)) {
        return fail(format!(
            "operator {name:?} is neither a sqlparser `BinaryOperator` variant, `Custom:<text>` \
             nor `Prefix:<UnaryOperator variant>`"
        ));
    } else if operators.iter().any(|name| name.starts_with("Prefix:")) {
        if !def.left.is_empty() || def.left_parameter.is_some() {
            return fail("a prefix operator has no left operand".to_string());
        }
        if def.nullability != "operands" {
            return fail(
                "a prefix operator is NULL when its operand is: drop `nullability`".to_string(),
            );
        }
        if def.result.starts_with('@') && def.result != "@right" {
            return fail("a prefix operator's type is a SQL type or `@right`".to_string());
        }
    }
    let mut dialects = Vec::new();
    for name in &def.dialects {
        match DIALECTS.iter().find(|(known, _)| known == name) {
            Some((_, path)) => dialects.push(*path),
            None => return fail(format!("unknown dialect {name:?}")),
        }
    }
    if tier == 1 && !dialects.is_empty() {
        return fail("a rule in `common/` applies to every dialect; move it".to_string());
    }
    if tier == 0 && dialects.is_empty() {
        return fail("a rule outside `common/` must name its `dialects`".to_string());
    }
    let extension = match &def.extension {
        None => 0,
        Some(name) => match PG_EXTENSIONS.iter().position(|known| known == name) {
            Some(at) if def.dialects == ["postgres"] && file.contains(EXTENSIONS_DIR) => 1 << at,
            Some(_) => {
                return fail(format!(
                    "a rule of extension {name:?} goes in `{EXTENSIONS_DIR}` with `dialects = [\"postgres\"]`"
                ))
            }
            None => return fail(format!("unknown extension {name:?}")),
        },
    };
    let left = operand_types(&def.left).map_err(|e| format!("rule {} ({file}): {e}", def.id))?;
    let right = operand_types(&def.right).map_err(|e| format!("rule {} ({file}): {e}", def.id))?;
    let any = operand_types(&def.any).map_err(|e| format!("rule {} ({file}): {e}", def.id))?;
    let known = if function {
        function_result(&def.result).is_some()
    } else {
        RESULTS.iter().any(|(name, _)| *name == def.result) || is_parameter_type(&def.result)
    };
    if !known {
        return fail(format!("unknown result type {:?}", def.result));
    }
    let mut parameters = def.left_parameter.iter().chain(&def.right_parameter);
    if let Some(parameter) = parameters.find(|ty| !is_parameter_type(ty)) {
        return fail(format!("unknown parameter type {parameter:?}"));
    }
    let nullabilities: &[(&str, &str)] = if function {
        &FUNCTION_NULLABILITIES
    } else {
        &NULLABILITIES
    };
    if positional(nullabilities, &def.nullability).is_none() {
        return fail(format!("unknown nullability {:?}", def.nullability));
    }
    Ok(Rule {
        def,
        function,
        file: file.to_string(),
        tier,
        operators,
        dialects,
        left,
        right,
        any,
        extension,
    })
}

/// A sqlparser variant name (rustc checks it exists), `Custom:<<=` or `Prefix:DoubleAt`.
fn is_operator(name: &str) -> bool {
    let name = name.strip_prefix("Prefix:").unwrap_or(name);
    match name.strip_prefix("Custom:") {
        Some(text) => !text.is_empty() && !text.contains(['"', '\\']),
        None => {
            name.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                && name.chars().all(|c| c.is_ascii_alphanumeric())
        }
    }
}

/// A SQL type, or an array of one (`ARRAY<TEXT>`), as a parameter may have.
fn is_parameter_type(name: &str) -> bool {
    match name
        .strip_prefix("ARRAY<")
        .and_then(|rest| rest.strip_suffix('>'))
    {
        Some(element) => is_parameter_type(element),
        None => is_sql_type(name),
    }
}

fn is_sql_type(name: &str) -> bool {
    SQL_TYPES.contains(&name) && name != "ARRAY"
}

/// The SQL types an operand predicate admits; `None` for any operand.
fn operand_types(names: &[String]) -> Result<Types, String> {
    if names.is_empty() {
        return Ok(None);
    }
    let mut pred = Pred {
        types: BTreeSet::new(),
        known: false,
    };
    for name in names {
        if name == "@known" {
            pred.known = true;
        } else if let Some((_, members)) = CLASSES.iter().find(|(class, _)| class == name) {
            pred.types.extend(members.iter().copied());
        } else if let Some(known) = SQL_TYPES.iter().find(|known| *known == name) {
            pred.types.insert(*known);
        } else {
            return Err(format!("unknown operand type {name:?}"));
        }
    }
    Ok(Some(pred))
}

/// The operands two rules both match, with their dialects; `None` when they share none.
struct Region<'r> {
    dialects: Vec<&'r str>,
    left: Types,
    right: Types,
    any: Types,
}

fn intersect<'r>(a: &'r Rule, b: &'r Rule) -> Option<Region<'r>> {
    let dialects: Vec<&str> = match (a.dialects.is_empty(), b.dialects.is_empty()) {
        (true, _) => b.dialects.clone(),
        (_, true) => a.dialects.clone(),
        _ => a
            .dialects
            .iter()
            .filter(|d| b.dialects.contains(d))
            .copied()
            .collect(),
    };
    if dialects.is_empty() && !(a.dialects.is_empty() && b.dialects.is_empty()) {
        return None;
    }
    let both = |x: &Types, y: &Types| match (x, y) {
        (None, other) | (other, None) => Some(other.clone()),
        (Some(x), Some(y)) => {
            let types: BTreeSet<&'static str> = match (x.known, y.known) {
                (true, true) => x.types.union(&y.types).copied().collect(),
                (true, false) => y.types.clone(),
                (false, true) => x.types.clone(),
                (false, false) => x.types.intersection(&y.types).copied().collect(),
            };
            let known = x.known && y.known;
            (known || !types.is_empty()).then_some(Some(Pred { types, known }))
        }
    };
    Some(Region {
        dialects,
        left: both(&a.left, &b.left)?,
        right: both(&a.right, &b.right)?,
        any: both(&a.any, &b.any)?,
    })
}

/// Whether `rule` matches every operand of `region`.
fn covers(rule: &Rule, region: &Region<'_>) -> bool {
    within(&region.left, &rule.left)
        && within(&region.right, &rule.right)
        && within(&region.any, &rule.any)
        && (rule.dialects.is_empty()
            || (!region.dialects.is_empty()
                && region.dialects.iter().all(|d| rule.dialects.contains(d))))
}

/// Within one tier, rules for one operator that match the same operands must agree, unless
/// an earlier rule decides those operands first: the earlier rule wins, so a later one it
/// covers would never apply, and a partial overlap would let file order decide silently.
fn check_overlaps(rules: &[Rule]) -> Result<(), String> {
    for (i, later) in rules.iter().enumerate() {
        let whole = Region {
            dialects: later.dialects.clone(),
            left: later.left.clone(),
            right: later.right.clone(),
            any: later.any.clone(),
        };
        for operator in &later.operators {
            let shadowing = rules[..i].iter().find(|earlier| {
                !gates(earlier, later)
                    && earlier.function == later.function
                    && earlier.tier == later.tier
                    && earlier.operators.contains(operator)
                    && covers(earlier, &whole)
            });
            if let Some(earlier) = shadowing {
                return Err(format!(
                    "rule {} ({}) never applies to {operator}: rule {} ({}) comes first and \
                     matches every operand it does",
                    later.def.id, later.file, earlier.def.id, earlier.file
                ));
            }
        }
        for (j, earlier) in rules[..i].iter().enumerate() {
            if gates(earlier, later)
                || earlier.function != later.function
                || earlier.tier != later.tier
                || earlier.outcome() == later.outcome()
            {
                continue;
            }
            for operator in later
                .operators
                .iter()
                .filter(|op| earlier.operators.contains(op))
            {
                let Some(region) = intersect(earlier, later) else {
                    continue;
                };
                let decided = rules[..j].iter().any(|first| {
                    !gates(first, later)
                        && first.function == later.function
                        && first.tier == later.tier
                        && first.operators.contains(operator)
                        && covers(first, &region)
                });
                let narrower = covers(
                    later,
                    &Region {
                        dialects: earlier.dialects.clone(),
                        left: earlier.left.clone(),
                        right: earlier.right.clone(),
                        any: earlier.any.clone(),
                    },
                ) && !covers(
                    earlier,
                    &Region {
                        dialects: later.dialects.clone(),
                        left: later.left.clone(),
                        right: later.right.clone(),
                        any: later.any.clone(),
                    },
                );
                let intended = earlier.def.shadows.contains(&later.def.id);
                if !(decided || narrower || intended) {
                    return Err(format!(
                        "rule {} ({}) overlaps rule {} ({}) for the same operands of {operator}; \
                         make the earlier rule narrower, the operand types disjoint, or list the \
                         later rule in the earlier one's `shadows`",
                        later.def.id, later.file, earlier.def.id, earlier.file
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Whether `earlier` requires an extension `later` does not: it applies only where the
/// extension is created, so it neither hides `later` nor conflicts with it.
fn gates(earlier: &Rule, later: &Rule) -> bool {
    earlier.extension != 0 && earlier.extension != later.extension
}

/// A dialect rule that repeats a `common/` rule, with the same operands and outcome, is an
/// error: the dialect inherits it already, unless another of its rules would catch the
/// operands first.
fn check_inherited(rules: &[Rule]) -> Result<(), String> {
    let same = |a: &Rule, b: &Rule| {
        a.function == b.function
            && a.left == b.left
            && a.right == b.right
            && a.any == b.any
            && a.outcome() == b.outcome()
    };
    for rule in rules
        .iter()
        .filter(|rule| rule.tier == 0 && !rule.dialects.is_empty())
    {
        for operator in &rule.operators {
            let Some(common) = rules.iter().find(|common| {
                common.tier == 1
                    && common.operators.contains(operator)
                    && same(rule, common)
                    && (common.dialects.is_empty()
                        || rule.dialects.iter().all(|d| common.dialects.contains(d)))
            }) else {
                continue;
            };
            let caught = rules.iter().any(|other| {
                other.tier == 0
                    && !std::ptr::eq(other, rule)
                    && other.function == rule.function
                    && other.operators.contains(operator)
                    && intersect(rule, other).is_some()
            });
            if !caught {
                return Err(format!(
                    "rule {} ({}) repeats rule {} ({}) for {operator}, which its dialects \
                     inherit; remove it",
                    rule.def.id, rule.file, common.def.id, common.file
                ));
            }
        }
    }
    Ok(())
}

/// Whether every operand `a` admits, `b` admits too.
fn within(a: &Types, b: &Types) -> bool {
    match (a, b) {
        (_, None) => true,
        (None, Some(_)) => false,
        (Some(_), Some(b)) if b.known => true,
        (Some(a), Some(b)) => !a.known && a.types.is_subset(&b.types),
    }
}

fn generate(rules: &[Rule], extensions: &[Extension]) -> String {
    let binary: Vec<&Rule> = rules.iter().filter(|rule| !rule.function).collect();
    let functions: Vec<&Rule> = rules.iter().filter(|rule| rule.function).collect();
    let mut out = generate_binary(&binary, extensions);
    out.push('\n');
    out.push_str(&generate_functions(&functions, extensions));
    out.push_str(
        "\n/// The dialects of `rules/dialects.toml`, which read other dialects' rules.\n",
    );
    let names: Vec<&str> = extensions
        .iter()
        .map(|(path, _)| &path["SqlDialect::Other(".len()..path.len() - 1])
        .collect();
    let _ = writeln!(
        out,
        "#[cfg(test)]\npub(crate) const EXTENDING_DIALECTS: &[&str] = &[{}];",
        names.join(", ")
    );
    out.push_str(
        "\n/// The bit of the extension `name` among those rules require; 0 for another.\n",
    );
    out.push_str("pub(crate) fn extension_bit(name: &str) -> u32 {\n    match name {\n");
    for (at, name) in PG_EXTENSIONS.iter().enumerate() {
        let _ = writeln!(out, "        {name:?} => {:#x},", 1u32 << at);
    }
    out.push_str("        _ => 0,\n    }\n}\n");
    let _ = writeln!(
        out,
        "\n/// The extensions rules require, by bit.\npub(crate) const EXTENSION_NAMES: &[&str] = &{PG_EXTENSIONS:?};"
    );
    out.push_str("\n/// The bit of the SQL type `sql` in an operand predicate; none for a type no rule can name.\n");
    out.push_str("fn type_bit(sql: &str) -> u128 {\n    match sql {\n");
    for name in SQL_TYPES {
        let _ = writeln!(out, "        {name:?} => {:#x},", type_bit(name));
    }
    let _ = writeln!(
        out,
        "        _ => 0,\n    }}\n}}\n\nconst KNOWN: u128 = {KNOWN:#x};"
    );
    out
}

fn generate_functions(rules: &[&Rule], extensions: &[Extension]) -> String {
    let mut entries: Vec<(&str, &Rule)> = rules
        .iter()
        .flat_map(|rule| {
            rule.operators
                .iter()
                .map(move |name| (name.as_str(), *rule))
        })
        .collect();
    entries.sort_by(|a, b| (a.0, a.1.tier).cmp(&(b.0, b.1.tier)));
    let mut out = String::from(
        "/// Every function inference rule, dialect rules first, each name's together.\n",
    );
    out.push_str("pub(crate) static FUNCTION_RULES: &[FunctionRule] = &[\n");
    let mut ranges: Vec<(&str, usize, usize)> = Vec::new();
    for (i, (name, rule)) in entries.iter().enumerate() {
        match ranges.last_mut() {
            Some((last, _, end)) if last == name => *end = i + 1,
            _ => ranges.push((name, i, i + 1)),
        }
        let def = &rule.def;
        let result = function_result(&def.result).unwrap();
        let nullability = positional(&FUNCTION_NULLABILITIES, &def.nullability).unwrap();
        let _ = writeln!(
            out,
            "    // rule {} ({}), {name}\n    FunctionRule {{\n        id: {:?},\n        \
             references: {},\n        reasoning: {:?},\n        dialects: &[{}],\n        \
             argument: {},\n        second: {},\n        any: {},\n        any_from: {},\n        any_to: {},\n        result: {result},\n        \
             nullability: {nullability},\n        extension: {:#x},\n    }},",
            def.id,
            rule.file,
            def.id,
            references(&def.reference),
            def.reasoning.trim(),
            applies_to(name, rule, rules, extensions),
            operand(&rule.left),
            operand(&rule.right),
            operand(&rule.any),
            def.any_from,
            match def.any_to {
                usize::MAX => "usize::MAX".to_string(),
                to => to.to_string(),
            },
            rule.extension,
        );
    }
    out.push_str("];\n\n");
    out.push_str(
        "/// The rules of the function `name` (upper case), in the order they are tried.\n",
    );
    out.push_str("pub(crate) fn function_rules(name: &str) -> &'static [FunctionRule] {\n");
    out.push_str("    match name {\n");
    for (name, start, end) in &ranges {
        let _ = writeln!(out, "        {name:?} => &FUNCTION_RULES[{start}..{end}],");
    }
    out.push_str("        _ => &[],\n    }\n}\n");
    out
}

fn generate_binary(rules: &[&Rule], extensions: &[Extension]) -> String {
    let mut entries: Vec<(&str, &Rule)> = rules
        .iter()
        .flat_map(|rule| rule.operators.iter().map(move |op| (op.as_str(), *rule)))
        .collect();
    entries.sort_by(|a, b| (a.0, a.1.tier).cmp(&(b.0, b.1.tier)));
    let mut out = String::from("// @generated by build.rs from rules/**/*.inference.toml\n\n");
    out.push_str(
        "/// Every inference rule per operator, dialect rules first, each operator's together.\n",
    );
    out.push_str("pub(crate) static BINARY_RULES: &[BinaryRule] = &[\n");
    let mut ranges: Vec<(&str, usize, usize)> = Vec::new();
    for (i, (op, rule)) in entries.iter().enumerate() {
        match ranges.last_mut() {
            Some((last, _, end)) if last == op => *end = i + 1,
            _ => ranges.push((op, i, i + 1)),
        }
        let def = &rule.def;
        let result = RESULTS
            .iter()
            .find(|(name, _)| *name == def.result)
            .map_or_else(
                || format!("RuleType::Sql({:?})", def.result),
                |(_, path)| (*path).to_string(),
            );
        let nullability = NULLABILITIES
            .iter()
            .find(|(name, _)| *name == def.nullability)
            .unwrap()
            .1;
        let _ = writeln!(
            out,
            "    // rule {} ({}), {op}\n    BinaryRule {{\n        id: {:?},\n        references: {},\n        \
             reasoning: {:?},\n        dialects: &[{}],\n        left: {},\n        right: {},\n        \
             result: {result},\n        nullability: {nullability},\n        left_parameter: {:?},\n        \
             right_parameter: {:?},\n        extension: {:#x},\n    }},",
            def.id,
            rule.file,
            def.id,
            references(&def.reference),
            def.reasoning.trim(),
            applies_to(op, rule, rules, extensions),
            operand(&rule.left),
            operand(&rule.right),
            def.left_parameter,
            def.right_parameter,
            rule.extension,
        );
    }
    out.push_str("];\n\n");
    out.push_str("/// The rules of `op`, in the order they are tried.\n");
    // `Variant { .. }` matches unit and tuple variants alike.
    out.push_str("#[allow(clippy::unneeded_struct_pattern)]\n");
    out.push_str("pub(crate) fn binary_rules(op: &BinaryOperator) -> &'static [BinaryRule] {\n");
    out.push_str("    match op {\n");
    let mut custom = Vec::new();
    let mut prefix = Vec::new();
    for (op, start, end) in &ranges {
        if let Some(variant) = op.strip_prefix("Prefix:") {
            prefix.push((variant, *start, *end));
            continue;
        }
        match op.strip_prefix("Custom:") {
            Some(text) => custom.push((text, *start, *end)),
            None => {
                let _ = writeln!(
                    out,
                    "        BinaryOperator::{op} {{ .. }} => &BINARY_RULES[{start}..{end}], // {}",
                    entries[*start].1.def.id
                );
            }
        }
    }
    out.push_str("        BinaryOperator::Custom(name) => custom_rules(name),\n");
    // `OPERATOR(schema.op)`, and the operators sqlparser splits, respelled `OPERATOR("op")`.
    out.push_str(
        "        BinaryOperator::PGCustomBinaryOperator(parts) => parts\n            .last()\n            .map_or(&[], |name| custom_rules(name.trim_matches('\"'))),\n",
    );
    out.push_str("        _ => &[],\n    }\n}\n\n");
    out.push_str("/// The rules of the operator sqlparser reads as `Custom(name)`.\n");
    out.push_str("fn custom_rules(name: &str) -> &'static [BinaryRule] {\n    match name {\n");
    for (text, start, end) in custom {
        let _ = writeln!(out, "        {text:?} => &BINARY_RULES[{start}..{end}],");
    }
    out.push_str("        _ => &[],\n    }\n}\n\n");
    out.push_str("/// The rules of the prefix operator `op`, in the order they are tried.\n");
    out.push_str("#[allow(clippy::unneeded_struct_pattern)]\n");
    out.push_str("pub(crate) fn prefix_rules(op: &UnaryOperator) -> &'static [BinaryRule] {\n");
    out.push_str("    match op {\n");
    for (variant, start, end) in prefix {
        let _ = writeln!(
            out,
            "        UnaryOperator::{variant} {{ .. }} => &BINARY_RULES[{start}..{end}],"
        );
    }
    out.push_str("        _ => &[],\n    }\n}\n");
    out
}

fn operand(types: &Types) -> String {
    match types {
        None => "None".to_string(),
        Some(pred) => format!(
            "Some({:#x} /* {} */)",
            pred.types
                .iter()
                .map(|name| type_bit(name))
                .fold(if pred.known { KNOWN } else { 0 }, |mask, bit| mask | bit),
            pred.known
                .then_some("@known")
                .into_iter()
                .chain(pred.types.iter().copied())
                .collect::<Vec<_>>()
                .join(" | ")
        ),
    }
}

/// The bit `@known` sets in an operand predicate; [`SQL_TYPES`] take the bits below it.
const KNOWN: u128 = 1 << 127;
const _: () = assert!(SQL_TYPES.len() < 127);

/// The bit of the SQL type `name` in an operand predicate.
fn type_bit(name: &str) -> u128 {
    let at = SQL_TYPES.iter().position(|known| *known == name).unwrap();
    1 << at
}
