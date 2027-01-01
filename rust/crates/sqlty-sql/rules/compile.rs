use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::rc::Rc;
use std::sync::LazyLock;

use serde::Deserialize;

mod automata;
mod rows;
mod signature;

use signature::{Repeat, Signature, Slot};

const DIALECTS: [(&str, &str); 7] = [
    ("postgres", "SqlDialect::POSTGRES"),
    ("mysql", "SqlDialect::MYSQL"),
    ("mariadb", "SqlDialect::MARIADB"),
    ("cockroachdb", "SqlDialect::COCKROACHDB"),
    ("sqlite", "SqlDialect::Sqlite"),
    ("clickhouse", "SqlDialect::ClickHouse"),
    ("duckdb", "SqlDialect::Other(\"duckdb\")"),
];

const PG_EXTENSIONS: [&str; 8] = [
    "hstore",
    "pg_trgm",
    "fuzzystrmatch",
    "pgcrypto",
    "ltree",
    "intarray",
    "vector",
    "postgis",
];

const EXTENSIONS_DIR: &str = "rules/postgres/extensions/";

const FLAVORS: [&str; 2] = ["mariadb", "cockroachdb"];

const DOCUMENTED: [&str; 7] = [
    "postgres",
    "mysql",
    "mariadb",
    "cockroachdb",
    "sqlite",
    "duckdb",
    "clickhouse",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SqlTypes {
    names: Vec<String>,
    ranks: Vec<Vec<String>>,
    converted: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    categories: BTreeMap<String, Vec<String>>,
    classes: BTreeMap<String, Vec<String>>,
}

static TYPES: LazyLock<SqlTypes> = LazyLock::new(|| {
    let types: SqlTypes = toml::from_str(include_str!("types.toml")).unwrap();
    assert!(types.names.len() + ARGUMENT_STATES.len() < 128);
    types
});

const ARGUMENT_STATES: [&str; 2] = ["@untyped", "@absent"];

const NODES: [&str; 19] = [
    "AllOp",
    "AnyOp",
    "Between",
    "Case",
    "Exists",
    "Extract",
    "ILike",
    "In",
    "Interval",
    "Is",
    "IsJson",
    "IsNormalized",
    "Like",
    "MatchAgainst",
    "MemberOf",
    "Prefixed",
    "RLike",
    "SimilarTo",
    "Tuple",
];

const RELATIONS: [(&str, &str); 2] = [
    ("CommonType", "COMMON_TYPE"),
    ("ComparedType", "COMPARED_TYPE"),
];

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

const NULLABILITIES: [(&str, &str); 5] = [
    ("operands", "RuleNullability::Operands"),
    ("nullable", "RuleNullability::Nullable"),
    ("non-null", "RuleNullability::NonNull"),
    ("short-circuit", "RuleNullability::ShortCircuit"),
    ("nonzero-divisor", "RuleNullability::NonzeroDivisor"),
];

const FUNCTION_RESULTS: [(&str, &str); 33] = [
    ("@any", "FunctionType::Any"),
    ("@unknown", "FunctionType::Unknown"),
    ("@code", "FunctionType::Code"),
    ("@ordered", "FunctionType::Ordered"),
    ("@ordered-mean", "FunctionType::OrderedMean"),
    ("@argument", "FunctionType::Argument(0)"),
    ("@argument(k)", "FunctionType::Argument({})"),
    ("@void", "FunctionType::Returns(Returns::Void)"),
    (
        "@argument-type(k)",
        "FunctionType::Returns(Returns::Arg({}))",
    ),
    ("@same(k)", "FunctionType::Returns(Returns::Same({}))"),
    ("@compared", "FunctionType::Returns(Returns::Compared)"),
    ("@common", "FunctionType::Returns(Returns::Common)"),
    ("@element(k)", "FunctionType::Returns(Returns::Elem({}))"),
    ("@array(k)", "FunctionType::Returns(Returns::ArrayOf({}))"),
    ("@first-known", "FunctionType::Returns(Returns::FirstKnown)"),
    (
        "@branches",
        "FunctionType::Returns(Returns::Branches(Guard::Holds))",
    ),
    (
        "@branches-present",
        "FunctionType::Returns(Returns::Branches(Guard::Present))",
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
    ("@series", "FunctionType::Returns(Returns::Series)"),
    ("@text(k)", "FunctionType::Returns(Returns::Text({}))"),
    ("@random", "FunctionType::Returns(Returns::Random)"),
    (
        "@date-part(k)",
        "FunctionType::Returns(Returns::DatePart({}))",
    ),
    ("@range(k)", "FunctionType::Returns(Returns::Range({}))"),
    (
        "@sequence(k)",
        "FunctionType::Returns(Returns::Sequence({}))",
    ),
    (
        "@multirange(k)",
        "FunctionType::Returns(Returns::Multirange({}))",
    ),
];

fn function_result(result: &str) -> Option<String> {
    if let Some(sql) = result.strip_prefix("@argument-as ") {
        return is_sql_type(sql).then(|| format!("FunctionType::ArgumentAs({sql:?})"));
    }
    if is_parameter_type(result) {
        return Some(format!("FunctionType::Sql({result:?})"));
    }
    positional(&FUNCTION_RESULTS, result)
}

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

const FUNCTION_NULLABILITIES: [(&str, &str); 12] = [
    ("non-null", "FunctionNullability::NonNull"),
    ("nullable", "FunctionNullability::Nullable"),
    (
        "aggregate",
        "FunctionNullability::Aggregate(Aggregate::Values)",
    ),
    (
        "aggregate-nullable",
        "FunctionNullability::Aggregate(Aggregate::Nullable)",
    ),
    (
        "aggregate-valued",
        "FunctionNullability::Aggregate(Aggregate::Valued)",
    ),
    (
        "aggregate-non-null",
        "FunctionNullability::Aggregate(Aggregate::NonNull)",
    ),
    ("strict", "FunctionNullability::Strict"),
    ("all-arguments", "FunctionNullability::AllArguments"),
    ("fallback", "FunctionNullability::Fallback"),
    ("leading(k)", "FunctionNullability::Leading({})"),
    ("branches", "FunctionNullability::Branches"),
    ("code", "FunctionNullability::Code"),
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleFile {
    #[serde(default)]
    rule: Vec<RuleDef>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleDef {
    id: String,
    signatures: Vec<String>,
    reference: BTreeMap<String, String>,
    #[serde(default)]
    versions: BTreeMap<String, String>,
    #[serde(default)]
    docs: BTreeMap<String, String>,
    reasoning: String,
    #[serde(default)]
    dialects: Vec<String>,
    #[serde(default)]
    nullability: Option<String>,
    #[serde(default)]
    shadows: Vec<String>,
    #[serde(default)]
    extension: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
struct Pred {
    types: BTreeSet<&'static str>,
    known: bool,
}

type Types = Option<Pred>;

struct Rule {
    def: Rc<RuleDef>,
    function: bool,
    file: String,
    tier: u8,
    operators: Vec<String>,
    dialects: Vec<&'static str>,
    shape: Shape,
    result: String,
    extension: u32,
}

impl Rule {
    fn agrees(&self, other: &Self) -> bool {
        let (ours, theirs) = (&self.shape, &other.shape);
        let same = |ours: Option<&str>, theirs: Option<&str>| {
            ours.zip(theirs).is_none_or(|(ours, theirs)| ours == theirs)
        };
        self.result == other.result
            && ours.nullability == theirs.nullability
            && same(ours.rest.as_deref(), theirs.rest.as_deref())
            && (0..ours.parameters.len()).all(|at| same(ours.parameter(at), theirs.parameter(at)))
    }

    fn outcome(&self) -> (&str, &str, &[Option<String>], Option<&str>) {
        (
            &self.result,
            &self.shape.nullability,
            &self.shape.parameters,
            self.shape.rest.as_deref(),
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
    let (row_files, sorted): (Vec<_>, Vec<_>) =
        { sorted.into_iter() }.partition(|(file, _)| file.ends_with(rows::SUFFIX));
    let mut rules: Vec<Rule> = Vec::new();
    for (file, text) in sorted {
        let parsed: RuleFile = toml::from_str(text).map_err(|e| format!("{file}: {e}"))?;
        let tier = u8::from(file.contains("/common/"));
        for def in parsed.rule {
            if let Some(other) = rules.iter().find(|r| r.def.id == def.id) {
                return Err(format!(
                    "rule {} ({file}): duplicate id, also in {}",
                    def.id, other.file
                ));
            }
            rules.extend(check(&Rc::new(def), file, tier)?);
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
    rules.sort_by_key(|rule| (rule.tier, !rule.file.contains(EXTENSIONS_DIR)));
    check_overlaps(&rules)?;
    check_inherited(&rules)?;
    Ok(generate(&rules, &extensions) + &rows::compile(&row_files, &extensions)?)
}

const DIALECTS_FILE: &str = "rules/dialects.toml";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExtensionDef {
    extends: Vec<String>,
    reasoning: String,
}

type Extension = (String, Vec<&'static str>);

fn extensions(text: &str) -> Result<Vec<Extension>, String> {
    let parsed: BTreeMap<String, ExtensionDef> =
        toml::from_str(text).map_err(|e| format!("{DIALECTS_FILE}: {e}"))?;
    parsed
        .into_iter()
        .map(|(name, def)| {
            let fail = |message: &str| Err(format!("{DIALECTS_FILE}: [{name}] {message}"));
            if DIALECTS.iter().any(|(known, _)| *known == name) && !FLAVORS.contains(&name.as_str())
            {
                return fail("is no flavor of another dialect, so it extends none");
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
            let rust = DIALECTS
                .iter()
                .find(|(known, _)| *known == name)
                .map_or_else(
                    || format!("SqlDialect::Other({name:?})"),
                    |(_, path)| path.to_string(),
                );
            Ok((rust, extends))
        })
        .collect()
}

fn references(def: &RuleDef) -> String {
    let by_dialect: Vec<(&str, &str)> = DOCUMENTED
        .iter()
        .filter_map(|dialect| Some((*dialect, def.reference.get(*dialect)?.trim())))
        .collect();
    let all: Vec<&str> = by_dialect.iter().map(|(_, text)| *text).collect();
    let each: Vec<String> = by_dialect
        .iter()
        .map(|(dialect, text)| {
            let rust = DIALECTS.iter().find(|(name, _)| name == dialect).unwrap().1;
            let (since, before) = versions(&def.versions[*dialect]).unwrap();
            format!(
                "Cited {{ dialect: {rust}, text: {text:?}, docs: {:?}, since: release(&{since:?}), before: {} }}",
                def.docs[*dialect],
                before.map_or("u32::MAX".to_string(), |before| format!("release(&{before:?})")),
            )
        })
        .collect();
    format!(
        "References {{ all: {:?}, each: &[{}] }}",
        all.join("; "),
        each.join(", ")
    )
}

fn versions(spec: &str) -> Option<(Vec<u32>, Option<Vec<u32>>)> {
    let release = |text: &str| -> Option<Vec<u32>> {
        let mut parts: Vec<u32> = text
            .split('.')
            .map(|part| part.parse().ok())
            .collect::<Option<_>>()?;
        while parts.len() > 1 && parts.last() == Some(&0) {
            parts.pop();
        }
        Some(parts)
    };
    let (since, before) = match spec.split_once(',') {
        Some((since, before)) => (since, Some(release(before.strip_prefix('<')?)?)),
        None => (spec, None),
    };
    let since = release(since.strip_prefix(">=")?)?;
    before
        .as_ref()
        .is_none_or(|before| since < *before)
        .then_some((since, before))
}

fn documentation(page: &str) -> bool {
    !page.is_empty()
        && !page.contains(char::is_whitespace)
        && (page.starts_with("https://") || !page.contains(':'))
}

fn applies_to(name: &str, rule: &Rule, rules: &[&Rule], extensions: &[Extension]) -> String {
    let mut dialects: Vec<&str> = rule.dialects.clone();
    let names = |dialect: &str| {
        rules.iter().any(|other| {
            other.extension == 0
                && other.dialects.contains(&dialect)
                && other.operators.iter().any(|n| n == name)
        })
    };
    for (dialect, extends) in extensions {
        if rule.function && names(dialect) {
            continue;
        }
        if rule.extension == 0 && inherits(extends, names, &rule.dialects) {
            dialects.push(dialect);
        }
    }
    dialects.join(", ")
}

fn inherits(extends: &[&str], names: impl Fn(&str) -> bool, dialects: &[&str]) -> bool {
    { extends.iter() }
        .find(|extended| names(extended))
        .is_some_and(|extended| dialects.contains(extended))
}

fn check(def: &Rc<RuleDef>, file: &str, tier: u8) -> Result<Vec<Rule>, String> {
    if def.id.trim().is_empty() {
        return Err(format!("{file}: a rule has an empty id"));
    }
    let named = |message: String| format!("rule {} ({file}): {message}", def.id);
    check_citations(def).map_err(named)?;
    let dialects = dialects(def, tier).map_err(named)?;
    let extension = extension(def, file).map_err(named)?;
    if def.signatures.is_empty() {
        return Err(named("`signatures` is empty".to_string()));
    }
    def.signatures
        .iter()
        .map(|text| {
            let signature = Signature::parse(text).map_err(named)?;
            let function =
                signature.is_function() || signature.names.iter().all(|name| is_node(name));
            let shape = match function {
                true => function_shape(def, &signature),
                false => operator_shape(def, &signature),
            };
            let shape = shape.map_err(named)?;
            Ok(Rule {
                def: Rc::clone(def),
                function,
                file: file.to_string(),
                tier,
                operators: signature.names,
                dialects: dialects.clone(),
                shape,
                result: signature.result,
                extension,
            })
        })
        .collect()
}

fn check_citations(def: &RuleDef) -> Result<(), String> {
    if def.reference.values().any(|text| text.trim().is_empty())
        || def.reference.is_empty()
        || def.reasoning.trim().is_empty()
    {
        return Err("`reference` and `reasoning` must not be empty".to_string());
    }
    for dialect in def.reference.keys() {
        if !DOCUMENTED.contains(&dialect.as_str()) {
            return Err(format!(
                "`reference.{dialect}`: cite one of {}",
                DOCUMENTED.join(", ")
            ));
        }
        let (Some(spec), Some(page)) = (def.versions.get(dialect), def.docs.get(dialect)) else {
            return Err(format!(
                "`reference.{dialect}` needs `versions.{dialect}` and `docs.{dialect}`"
            ));
        };
        if versions(spec).is_none() {
            return Err(format!(
                "`versions.{dialect}` {spec:?} is not `>=X` or `>=X,<Y`"
            ));
        }
        if !documentation(page) {
            return Err(format!(
                "`docs.{dialect}` {page:?} is not a page of the documentation or an https URL"
            ));
        }
    }
    let uncited = (def.versions.keys().chain(def.docs.keys()))
        .find(|dialect| !def.reference.contains_key(*dialect));
    uncited.map_or(Ok(()), |dialect| {
        Err(format!(
            "`{dialect}` has versions or docs but no `reference.{dialect}`"
        ))
    })
}

fn dialects(def: &RuleDef, tier: u8) -> Result<Vec<&'static str>, String> {
    let dialects: Vec<&'static str> = (def.dialects.iter())
        .map(|name| {
            (DIALECTS.iter().find(|(known, _)| known == name))
                .map(|(_, path)| *path)
                .ok_or_else(|| format!("unknown dialect {name:?}"))
        })
        .collect::<Result<_, _>>()?;
    match (tier, dialects.is_empty()) {
        (1, false) => Err("a rule in `common/` applies to every dialect; move it".to_string()),
        (0, true) => Err("a rule outside `common/` must name its `dialects`".to_string()),
        _ => Ok(dialects),
    }
}

fn extension(def: &RuleDef, file: &str) -> Result<u32, String> {
    let Some(name) = &def.extension else {
        return Ok(0);
    };
    match PG_EXTENSIONS.iter().position(|known| known == name) {
        Some(at) if def.dialects == ["postgres"] && file.contains(EXTENSIONS_DIR) => Ok(1 << at),
        Some(_) => Err(format!(
            "a rule of extension {name:?} goes in `{EXTENSIONS_DIR}` with `dialects = [\"postgres\"]`"
        )),
        None => Err(format!("unknown extension {name:?}")),
    }
}

#[derive(Default)]
struct Shape {
    left: Types,
    right: Types,
    any: Types,
    any_from: usize,
    any_to: usize,
    parameters: Vec<Option<String>>,
    rest: Option<String>,
    nullability: String,
}

impl Shape {
    fn parameter(&self, position: usize) -> Option<&str> {
        self.parameters.get(position)?.as_deref()
    }
}

fn function_shape(def: &RuleDef, signature: &Signature) -> Result<Shape, String> {
    let open = Slot {
        repeat: Repeat::Rest,
        ..Slot::default()
    };
    let split = match signature.slots.as_slice() {
        slots @ [.., last] if last.repeat == Repeat::Once && !signature.is_function() => {
            Some((&open, slots))
        }
        slots => slots.split_last(),
    };
    let Some((last, leading)) = split else {
        return Err(
            "a function signature ends with `...`: the function catalog has its arity".to_string(),
        );
    };
    let any_to = match last.repeat {
        Repeat::Rest => usize::MAX,
        Repeat::Times(times) if last.any && times > 0 => leading.len() + times,
        _ => {
            return Err(
                "a function signature ends with `...`: the function catalog has its arity"
                    .to_string(),
            )
        }
    };
    let reads = |slot: &Slot| slot.any || !slot.types.is_empty();
    let shape = match (leading, last.any) {
        (_, true) if leading.iter().any(reads) || last.types.is_empty() => {
            return Err("`any` gives types to arguments no other operand does".to_string());
        }
        (_, true) if signature.slots.iter().any(|slot| slot.parameter.is_some()) => {
            return Err("a signature with `any` gives no parameter types".to_string());
        }
        (_, true) => Shape {
            any: operand_types(&last.types)?,
            any_from: leading.len(),
            ..Shape::default()
        },
        (_, false) if !last.types.is_empty() => {
            return Err("only an `any` operand repeats its types".to_string());
        }
        _ if leading.iter().skip(2).any(reads) => {
            return Err("a function rule reads the first two arguments only".to_string());
        }
        _ => {
            let types = |at: usize| {
                leading
                    .get(at)
                    .map_or(Ok(Types::default()), |slot| operand_types(&slot.types))
            };
            Shape {
                left: types(0)?,
                right: types(1)?,
                ..Shape::default()
            }
        }
    };
    if leading.iter().any(|slot| slot.any) {
        return Err("`any` is for the repeated operand".to_string());
    }
    let parameters = signature.slots.iter().flat_map(|slot| &slot.parameter);
    if let Some(unknown) = { parameters }.find(|ty| !is_parameter(ty)) {
        return Err(format!("unknown parameter type {unknown:?}"));
    }
    if function_result(&signature.result).is_none() {
        return Err(format!("unknown result type {:?}", signature.result));
    }
    let Some(nullability) = &def.nullability else {
        return Err("a function rule needs `nullability`".to_string());
    };
    if positional(&FUNCTION_NULLABILITIES, nullability).is_none() {
        return Err(format!("unknown nullability {nullability:?}"));
    }
    Ok(Shape {
        any_to,
        parameters: leading_parameters(leading, last.parameter.is_some()),
        rest: last.parameter.clone(),
        nullability: nullability.clone(),
        ..shape
    })
}

fn leading_parameters(slots: &[Slot], all: bool) -> Vec<Option<String>> {
    let last = slots.iter().rposition(|slot| slot.parameter.is_some());
    let given = match all {
        true => slots.len(),
        false => last.map_or(0, |last| last + 1),
    };
    { slots.iter().take(given) }
        .map(|slot| slot.parameter.clone())
        .collect()
}

fn operator_shape(def: &RuleDef, signature: &Signature) -> Result<Shape, String> {
    if let Some(name) = signature.names.iter().find(|name| !is_operator(name)) {
        return Err(format!(
            "{name:?} is neither an upper-case function, a sqlparser `BinaryOperator` variant, `Custom:<text>` \
             nor `Prefix:<UnaryOperator variant>`"
        ));
    }
    let prefix = signature
        .names
        .iter()
        .any(|name| name.starts_with("Prefix:"));
    let (left, right) = match signature.slots.as_slice() {
        [right] if prefix => (&Slot::default(), right),
        [left, right] if !prefix => (left, right),
        [both] if both.repeat == Repeat::Times(2) => (both, both),
        _ if prefix => return Err("a prefix operator has one operand".to_string()),
        _ => return Err("an infix operator has two operands".to_string()),
    };
    if [left, right]
        .iter()
        .any(|slot| slot.any || !matches!(slot.repeat, Repeat::Once | Repeat::Times(2)))
        || (signature.slots.len() == 2 && right.repeat != Repeat::Once)
    {
        return Err(
            "an operand of an operator does not repeat, except `T{2}` for both".to_string(),
        );
    }
    if let Some(state) = { [left, right].iter() }
        .flat_map(|slot| &slot.types)
        .find(|name| ARGUMENT_STATES.contains(&name.as_str()))
    {
        return Err(format!(
            "{state} is for the arguments of functions and syntax"
        ));
    }
    let nullability = def.nullability.as_deref().unwrap_or("operands");
    if prefix && nullability != "operands" {
        return Err(
            "a prefix operator is NULL when its operand is: drop `nullability`".to_string(),
        );
    }
    let result = signature.result.as_str();
    if prefix && result.starts_with('@') && result != "@right" {
        return Err("a prefix operator's type is a SQL type or `@right`".to_string());
    }
    if !RESULTS.iter().any(|(name, _)| *name == result) && !is_parameter_type(result) {
        return Err(format!("unknown result type {result:?}"));
    }
    let parameters = [&left.parameter, &right.parameter];
    if let Some(unknown) = parameters
        .into_iter()
        .flatten()
        .find(|ty| !is_parameter(ty))
    {
        return Err(format!("unknown parameter type {unknown:?}"));
    }
    if positional(&NULLABILITIES, nullability).is_none() {
        return Err(format!("unknown nullability {nullability:?}"));
    }
    Ok(Shape {
        left: operand_types(&left.types)?,
        right: operand_types(&right.types)?,
        parameters: vec![left.parameter.clone(), right.parameter.clone()],
        nullability: nullability.to_string(),
        ..Shape::default()
    })
}

fn is_node(name: &str) -> bool {
    let (node, word) = name.split_once(':').unwrap_or((name, "_"));
    NODES.contains(&node) && signature::is_upper(word)
}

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

fn is_parameter(name: &str) -> bool {
    name == "@common" || is_parameter_type(name)
}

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
    name != "ARRAY" && TYPES.names.iter().any(|known| known == name)
}

fn operand_types(names: &[String]) -> Result<Types, String> {
    if names.is_empty() {
        return Ok(None);
    }
    let mut pred = Pred {
        types: BTreeSet::new(),
        known: false,
    };
    for name in names {
        match name.as_str() {
            "@known" => pred.known = true,
            _ if let Some(members) = members(name) => pred.types.extend(members),
            _ if let Some(state) = ARGUMENT_STATES.iter().find(|state| *state == name) => {
                pred.types.insert(*state);
            }
            _ => return Err(format!("unknown operand type {name:?}")),
        }
    }
    Ok(Some(pred))
}

fn members(name: &str) -> Option<Vec<&'static str>> {
    let class = name
        .strip_prefix('@')
        .and_then(|name| TYPES.classes.get(name));
    let known = || TYPES.names.iter().find(|known| *known == name);
    class
        .map(|members| members.iter().map(String::as_str).collect())
        .or_else(|| known().map(|known| vec![known.as_str()]))
}

fn alternatives(names: &[String]) -> String {
    let members = |name: &String| members(name).unwrap();
    let quoted: Vec<String> = (names.iter().flat_map(members)).map(variant).collect();
    quoted.join(" | ")
}

fn variant(name: &str) -> String {
    let words: String = match name {
        "ARRAY<INT>" => "INT_ARRAY".to_string(),
        "\"CHAR\"" => "QUOTED_CHAR".to_string(),
        name => name.to_string(),
    }
    .split('_')
    .map(|word| {
        let (first, rest) = word.split_at(1);
        format!("{first}{}", rest.to_lowercase())
    })
    .collect();
    format!("TypeName::{words}")
}

fn generate_names() -> String {
    let arms = |arm: fn(&str, String) -> String| -> String {
        { TYPES.names.iter() }
            .map(|name| arm(name, variant(name)))
            .collect()
    };
    let variants =
        arms(|_, variant| format!("    {},\n", variant.trim_start_matches("TypeName::")));
    let named = arms(|name, variant| format!("            {name:?} => {variant},\n"));
    let text = arms(|name, variant| format!("            {variant} => {name:?},\n"));
    format!(
        "\n/// A SQL type name `types.toml` lists, or another.\n\
         #[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub(crate) enum TypeName {{\n{variants}    Other,\n}}\n\n\
         impl TypeName {{\n    pub(crate) fn named(sql: &str) -> TypeName {{\n        match sql {{\n{named}            \
         _ => TypeName::Other,\n        }}\n    }}\n\n    pub(crate) fn text(self) -> Option<&'static str> {{\n        \
         Some(match self {{\n{text}            TypeName::Other => return None,\n        }})\n    }}\n}}\n"
    )
}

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
                (true, false) => y.typed(),
                (false, true) => x.typed(),
                (false, false) => x.types.intersection(&y.types).copied().collect(),
            };
            let types = match literal(x, y) || literal(y, x) {
                true => types.into_iter().chain(["@untyped"]).collect(),
                false => types,
            };
            let known = x.known && y.known;
            (known || !types.is_empty()).then_some(Some(Pred { types, known }))
        }
    };
    Some(Region {
        dialects,
        left: both(&a.shape.left, &b.shape.left)?,
        right: both(&a.shape.right, &b.shape.right)?,
        any: both(&a.shape.any, &b.shape.any)?,
    })
}

impl Pred {
    fn typed(&self) -> BTreeSet<&'static str> {
        { self.types.iter().copied() }
            .filter(|name| !ARGUMENT_STATES.contains(name))
            .collect()
    }
}

fn literal(untyped: &Pred, text: &Pred) -> bool {
    untyped.types.contains("@untyped") && (text.known || text.types.contains("TEXT"))
}

fn whole(rule: &Rule) -> Region<'_> {
    Region {
        dialects: rule.dialects.clone(),
        left: rule.shape.left.clone(),
        right: rule.shape.right.clone(),
        any: rule.shape.any.clone(),
    }
}

fn covers(rule: &Rule, region: &Region<'_>) -> bool {
    within(&region.left, &rule.shape.left)
        && within(&region.right, &rule.shape.right)
        && within(&region.any, &rule.shape.any)
        && (rule.dialects.is_empty()
            || (!region.dialects.is_empty()
                && region.dialects.iter().all(|d| rule.dialects.contains(d))))
}

fn check_overlaps(rules: &[Rule]) -> Result<(), String> {
    for (i, later) in rules.iter().enumerate() {
        let all = whole(later);
        for operator in &later.operators {
            let shadowing = rules[..i].iter().find(|earlier| {
                !gates(earlier, later)
                    && earlier.function == later.function
                    && earlier.tier == later.tier
                    && earlier.operators.contains(operator)
                    && covers(earlier, &all)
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
                || earlier.agrees(later)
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
                let narrower = covers(later, &whole(earlier)) && !covers(earlier, &whole(later));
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

fn gates(earlier: &Rule, later: &Rule) -> bool {
    earlier.extension != 0 && earlier.extension != later.extension
}

fn check_inherited(rules: &[Rule]) -> Result<(), String> {
    let same = |a: &Rule, b: &Rule| {
        a.function == b.function
            && a.shape.left == b.shape.left
            && a.shape.right == b.shape.right
            && a.shape.any == b.shape.any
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

fn within(a: &Types, b: &Types) -> bool {
    match (a, b) {
        (_, None) => true,
        (None, Some(_)) => false,
        (Some(a), Some(b)) if b.known => { ARGUMENT_STATES.iter() }.all(|ty| !a.types.contains(ty)),
        (Some(a), Some(b)) => !a.known && a.types.is_subset(&b.types),
    }
}

fn generate(rules: &[Rule], extensions: &[Extension]) -> String {
    let binary: Vec<&Rule> = rules.iter().filter(|rule| !rule.function).collect();
    let functions: Vec<&Rule> = rules.iter().filter(|rule| rule.function).collect();
    let mut out = generate_binary(&binary, extensions);
    out.push('\n');
    out.push_str(&generate_functions(&functions, extensions));
    out.push_str(&generate_names());
    out.push_str(&generate_types());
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
    let _ = writeln!(
        out,
        "\nconst KNOWN: u128 = {KNOWN:#x};\nconst UNTYPED: u128 = {:#x};\nconst ABSENT: u128 = {:#x};",
        type_bit("@untyped"),
        type_bit("@absent"),
    );
    out
}

fn generate_types() -> String {
    let arms = |arms: &mut dyn Iterator<Item = (&[String], String)>| -> String {
        arms.map(|(names, value)| format!("        {} => {value},\n", alternatives(names)))
            .collect()
    };
    let canonical: Vec<&str> = (TYPES.ranks.iter())
        .filter_map(|names| names.first().map(String::as_str))
        .collect();
    let ranks = arms(
        &mut (TYPES.ranks.iter().enumerate()).map(|(at, names)| (&**names, format!("Some({at})"))),
    );
    let mut out = format!(
        "\n/// The number types, narrowest first.\npub(crate) const RANKED: [&str; {}] = {canonical:?};\n\n\
         pub(crate) fn numeric_rank(name: TypeName) -> Option<usize> {{\n    match name {{\n{ranks}        _ => None,\n    }}\n}}\n",
        canonical.len(),
    );
    for (dialect, converted) in &TYPES.converted {
        let rank = |name: &str| canonical.iter().position(|known| *known == name).unwrap();
        let converted = arms(
            &mut { converted.iter() }.map(|(to, names)| (&**names, format!("Some({})", rank(to)))),
        );
        let _ = writeln!(
            out,
            "\npub(crate) fn {dialect}_numeric_rank(name: TypeName) -> Option<usize> {{\n    match name {{\n{converted}        \
             _ => numeric_rank(name),\n    }}\n}}",
        );
    }
    let categories: Vec<&str> = TYPES.categories.keys().map(String::as_str).collect();
    let arms = arms(
        &mut { TYPES.categories.iter() }
            .map(|(category, names)| (&**names, format!("Some(Category::{category})"))),
    );
    let _ = writeln!(
        out,
        "\n#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub(crate) enum Category {{\n    {},\n}}\n\n\
         pub(crate) fn category(name: TypeName) -> Option<Category> {{\n    match name {{\n{arms}        _ => None,\n    }}\n}}",
        categories.join(",\n    "),
    );
    out
}

fn parameter_source(parameter: Option<&str>) -> String {
    match parameter {
        None => "None".to_string(),
        Some("@common") => "Some(Parameter::Common)".to_string(),
        Some(name) => format!("Some(Parameter::Type({name:?}))"),
    }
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
        let result = function_result(&rule.result).unwrap();
        let nullability = positional(&FUNCTION_NULLABILITIES, &rule.shape.nullability).unwrap();
        let _ = writeln!(
            out,
            "    // rule {} ({}), {name}\n    FunctionRule {{\n        id: {:?},\n        \
             references: {},\n        reasoning: {:?},\n        dialects: &[{}],\n        \
             argument: {},\n        second: {},\n        any: {},\n        any_from: {},\n        any_to: {},\n        parameters: &[{}],\n        rest: {},\n        result: {result},\n        \
             nullability: {nullability},\n        extension: {:#x},\n    }},",
            def.id,
            rule.file,
            def.id,
            references(def),
            def.reasoning.trim(),
            applies_to(name, rule, rules, extensions),
            operand(&rule.shape.left),
            operand(&rule.shape.right),
            operand(&rule.shape.any),
            rule.shape.any_from,
            match rule.shape.any_to {
                usize::MAX => "usize::MAX".to_string(),
                to => to.to_string(),
            },
            { &rule.shape.parameters }
                .iter()
                .map(|parameter| parameter_source(parameter.as_deref()))
                .collect::<Vec<_>>()
                .join(", "),
            parameter_source(rule.shape.rest.as_deref()),
            rule.extension,
        );
    }
    out.push_str("];\n\n");
    out.push_str(
        "/// The rules of the function `name` (upper case), in the order they are tried.\n",
    );
    out.push_str("pub(crate) fn function_rules(name: &str) -> &'static [FunctionRule] {\n");
    out.push_str(
        "    FUNCTION_NAMES\n        .binary_search_by(|(known, _, _)| known.cmp(&name))\n",
    );
    out.push_str("        .map_or(&[], |at| &FUNCTION_RULES[FUNCTION_NAMES[at].1..FUNCTION_NAMES[at].2])\n}\n\n");
    out.push_str("static FUNCTION_NAMES: &[(&str, usize, usize)] = &[\n");
    for (name, start, end) in &ranges {
        let _ = writeln!(out, "    ({name:?}, {start}, {end}),");
    }
    out.push_str("];\n");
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
    for (op, rule) in &entries {
        let def = &rule.def;
        let result = RESULTS
            .iter()
            .find(|(name, _)| *name == rule.result)
            .map_or_else(
                || format!("RuleType::Sql({:?})", rule.result),
                |(_, path)| (*path).to_string(),
            );
        let nullability = NULLABILITIES
            .iter()
            .find(|(name, _)| *name == rule.shape.nullability)
            .unwrap()
            .1;
        let _ = writeln!(
            out,
            "    // rule {} ({}), {op}({}, {})\n    BinaryRule {{\n        id: {:?},\n        references: {},\n        \
             reasoning: {:?},\n        \
             result: {result},\n        nullability: {nullability},\n        left_parameter: {},\n        \
             right_parameter: {},\n        extension: {:#x},\n    }},",
            def.id,
            rule.file,
            type_names(&rule.shape.left),
            type_names(&rule.shape.right),
            def.id,
            references(def),
            def.reasoning.trim(),
            parameter_source(rule.shape.parameter(0)),
            parameter_source(rule.shape.parameter(1)),
            rule.extension,
        );
    }
    out.push_str("];\n\n");
    out.push_str(&automata::symbols(&entries, rules, extensions));
    out
}

fn type_names(types: &Types) -> String {
    types.as_ref().map_or("_".to_string(), |types| {
        (types.known.then_some("@known").into_iter())
            .chain(types.types.iter().copied())
            .collect::<Vec<_>>()
            .join(" | ")
    })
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
            type_names(types),
        ),
    }
}

const KNOWN: u128 = 1 << 127;

fn type_bit(name: &str) -> u128 {
    let mut names = { TYPES.names.iter().map(String::as_str) }.chain(ARGUMENT_STATES);
    let at = names.position(|known| known == name).unwrap();
    1 << at
}
