use std::collections::BTreeSet;
use std::fmt::Write as _;

use serde::Deserialize;

const LANGUAGES: [(&str, &str); 3] = [
    ("python", "Python"),
    ("go", "Go"),
    ("typescript", "TypeScript"),
];

const DIALECTS: [&str; 17] = [
    "postgres",
    "mysql",
    "sqlite",
    "clickhouse",
    "generic",
    "ansi",
    "bigquery",
    "databricks",
    "duckdb",
    "hive",
    "mssql",
    "oracle",
    "redshift",
    "snowflake",
    "spark",
    "sparksql",
    "teradata",
];

const PLACEHOLDERS: [(&str, &str); 3] = [
    ("native", "Native"),
    ("percent", "Percent"),
    ("percent-or-native", "PercentOrNative"),
];

const BEHAVIOURS: [(&str, &str); 16] = [
    ("dates-with-offset", "DatesWithOffset"),
    ("dialect-bound", "DialectBound"),
    ("lone-value", "LoneValue"),
    ("named-params", "NamedParams"),
    ("none-is-no-params", "NoneIsNoParams"),
    ("prepares", "Prepares"),
    ("runs-prepared", "RunsPrepared"),
    ("sends-text", "SendsText"),
    ("serializes-booleans", "SerializesBooleans"),
    ("serializes-dates", "SerializesDates"),
    ("serializes-json", "SerializesJson"),
    ("text-is-sequence", "TextIsSequence"),
    ("type-form", "TypeForm"),
    ("undefined-is-null", "UndefinedIsNull"),
    ("unknown-arrays-as-text", "UnknownArraysAsText"),
    ("untyped-parameters", "UntypedParameters"),
];

const KINDS: [&str; 26] = [
    "bool",
    "int8",
    "int16",
    "int24",
    "int32",
    "int64",
    "uint8",
    "uint16",
    "uint24",
    "uint32",
    "uint64",
    "float32",
    "float64",
    "decimal",
    "text",
    "bytes",
    "json",
    "date",
    "time",
    "timestamp",
    "uuid",
    "interval",
    "network",
    "macaddr",
    "oid",
    "geometry",
];

const PARAMS: [(&str, &str); 5] = [
    ("argument", "Argument"),
    ("mapping", "Mapping"),
    ("rows", "Rows"),
    ("variadic", "Variadic"),
    ("variadic-rows", "VariadicRows"),
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    driver: Head,
    #[serde(default)]
    receivers: Vec<Receiver>,
    #[serde(default)]
    calls: Vec<Call>,
    #[serde(default)]
    values: Vec<Values>,
    #[serde(default)]
    sends: Vec<Sends>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct Head {
    id: String,
    language: String,
    package: String,
    dialects: Vec<String>,
    title: Option<String>,
    #[serde(default)]
    default: bool,
    #[serde(default)]
    placeholders: toml::Table,
    #[serde(default)]
    behaviours: Vec<String>,
    #[serde(default)]
    via: Vec<String>,
    rows: Option<String>,
    typed_rows: Option<String>,
    #[serde(default)]
    options: Vec<String>,
    #[serde(default)]
    rewriters: Vec<String>,
    #[serde(default)]
    mappers: Vec<String>,
    #[serde(default)]
    nullable: Vec<String>,
    #[serde(default)]
    null_wrappers: Vec<String>,
    reference: String,
    docs: String,
    versions: String,
    reasoning: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Receiver {
    id: String,
    #[serde(default)]
    classes: Vec<String>,
    #[serde(default)]
    constructors: Vec<String>,
    #[serde(default)]
    objects: Vec<String>,
    reference: String,
    docs: String,
    versions: String,
    reasoning: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct Call {
    id: String,
    #[serde(default)]
    methods: Vec<String>,
    #[serde(default)]
    functions: Vec<String>,
    #[serde(default)]
    packages: Vec<String>,
    #[serde(rename = "type")]
    type_name: Option<String>,
    dest: Option<String>,
    dest_names: Option<String>,
    #[serde(default = "receiver")]
    on: String,
    #[serde(default)]
    query: usize,
    params: String,
    #[serde(default)]
    keywords: Vec<String>,
    #[serde(default)]
    rows: bool,
    #[serde(default)]
    builds_rows: bool,
    reads: Option<String>,
    #[serde(default)]
    wraps: Vec<String>,
    #[serde(default = "yes")]
    chained_reads: bool,
    #[serde(default)]
    behaviours: Vec<String>,
    reference: String,
    docs: String,
    versions: String,
    reasoning: String,
}

fn receiver() -> String {
    "receiver".into()
}

fn yes() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Values {
    id: String,
    reads: toml::Table,
    #[serde(default)]
    arrays: toml::Table,
    #[serde(default)]
    binds: toml::Table,
    #[serde(default)]
    classes: toml::Table,
    otherwise: Option<String>,
    #[serde(default)]
    baseline: bool,
    reference: String,
    docs: String,
    versions: String,
    reasoning: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sends {
    id: String,
    strict: Vec<String>,
    reference: String,
    docs: String,
    versions: String,
    reasoning: String,
}

struct Provenance<'a> {
    id: &'a str,
    reference: &'a str,
    docs: &'a str,
    versions: &'a str,
    reasoning: &'a str,
}

struct Parsed {
    name: String,
    variant: &'static str,
    file: File,
}

/// Rust source of the driver table of `files`, each a path such as
/// `drivers/python/psycopg.driver.toml` and its text.
pub fn compile(files: &[(String, String)]) -> Result<String, String> {
    let mut parsed = Vec::with_capacity(files.len());
    let mut ids = BTreeSet::new();
    for (path, text) in files {
        let driver = parse(path, text).map_err(|e| format!("{path}: {e}"))?;
        for id in entry_ids(&driver.file) {
            if !ids.insert(id.to_string()) {
                return Err(format!("{path}: id {id:?} is used twice"));
            }
        }
        parsed.push(driver);
    }
    check_defaults(&parsed)?;
    Ok(generate(&parsed))
}

fn parse(path: &str, text: &str) -> Result<Parsed, String> {
    let (language, name) = path
        .strip_prefix("drivers/")
        .and_then(|rest| rest.strip_suffix(".driver.toml"))
        .and_then(|rest| rest.split_once('/'))
        .ok_or("a definition must be drivers/<language>/<driver>.driver.toml")?;
    let variant = LANGUAGES
        .iter()
        .find(|(known, _)| *known == language)
        .map(|(_, variant)| *variant)
        .ok_or_else(|| format!("unknown language {language:?}"))?;
    let file: File = toml::from_str(text).map_err(|e| e.message().to_string())?;
    let head = &file.driver;
    let id = format!("{language}.{name}");
    if head.id != id {
        return Err(format!("[driver] id must be {id:?}"));
    }
    if head.language != language {
        return Err(format!("[driver] language must be {language:?}"));
    }
    if head.package.is_empty() {
        return Err("[driver] package is empty".into());
    }
    if let Some(dialect) = head
        .dialects
        .iter()
        .find(|d| !DIALECTS.contains(&d.as_str()))
    {
        return Err(format!("[driver] unknown dialect {dialect:?}"));
    }
    if head.dialects.is_empty() {
        return Err("[driver] dialects is empty".into());
    }
    for entry in provenances(&file) {
        check(&entry, &id)?;
    }
    for values in &file.values {
        check_values(values, language == "go")?;
        if values.baseline && !head.default {
            return Err(format!("{}: baseline needs a default driver", values.id));
        }
    }
    if let Some(sends) = file.sends.iter().find(|sends| sends.strict.is_empty()) {
        return Err(format!("{}: strict is empty", sends.id));
    }
    for (dialect, style) in &head.placeholders {
        if dialect != "default" && !DIALECTS.contains(&dialect.as_str()) {
            return Err(format!(
                "[driver] placeholders: unknown dialect {dialect:?}"
            ));
        }
        let style = style.as_str().unwrap_or_default();
        variant_of(&PLACEHOLDERS, style, "[driver] placeholders")?;
    }
    for behaviour in &head.behaviours {
        variant_of(&BEHAVIOURS, behaviour, "[driver] behaviours")?;
    }
    for receiver in &file.receivers {
        if receiver.classes.is_empty()
            && receiver.constructors.is_empty()
            && receiver.objects.is_empty()
        {
            return Err(format!(
                "{}: declares no classes, constructors or objects",
                receiver.id
            ));
        }
    }
    for call in &file.calls {
        check_call(call)?;
    }
    Ok(Parsed {
        name: name.to_string(),
        variant,
        file,
    })
}

fn check_values(values: &Values, lists: bool) -> Result<(), String> {
    let id = &values.id;
    if values.reads.is_empty() {
        return Err(format!("{id}: reads is empty"));
    }
    let shape = if lists { "a list of types" } else { "a string" };
    for (table, entries) in [
        ("reads", &values.reads),
        ("arrays", &values.arrays),
        ("binds", &values.binds),
    ] {
        for (key, host) in entries {
            if !KINDS.contains(&key.as_str()) && key.chars().any(char::is_lowercase) {
                return Err(format!(
                    "{id}: {table}.{key} is neither a SQL type name nor one of {}",
                    KINDS.join(", ")
                ));
            }
            if host_types(host, lists).is_none() {
                return Err(format!("{id}: {table}.{key} is not {shape}"));
            }
        }
    }
    if let Some((class, _)) = values.classes.iter().find(|(_, host)| !host.is_str()) {
        return Err(format!("{id}: classes.{class} is not a string"));
    }
    Ok(())
}

fn host_types(host: &toml::Value, lists: bool) -> Option<Vec<&str>> {
    match host {
        toml::Value::String(one) if !lists => Some(vec![one.as_str()]),
        toml::Value::Array(many) if lists && !many.is_empty() => {
            many.iter().map(toml::Value::as_str).collect()
        }
        _ => None,
    }
}

fn check_defaults(drivers: &[Parsed]) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for driver in drivers.iter().filter(|d| d.file.driver.default) {
        let head = &driver.file.driver;
        if driver.file.values.is_empty() {
            return Err(format!("{}: default needs values", head.id));
        }
        for dialect in &head.dialects {
            if !seen.insert((head.language.as_str(), dialect.as_str())) {
                return Err(format!(
                    "{}: a second default for {} {dialect}",
                    head.id, head.language
                ));
            }
        }
    }
    Ok(())
}

fn check_call(call: &Call) -> Result<(), String> {
    let id = &call.id;
    if call.methods.is_empty() == call.functions.is_empty() {
        return Err(format!("{id}: declares either methods or functions"));
    }
    if let Some(function) = call.functions.iter().find(|f| !f.contains('.')) {
        return Err(format!(
            "{id}: function {function:?} is not a qualified name"
        ));
    }
    if call.builds_rows && call.rows {
        return Err(format!("{id}: rows and builds-rows exclude each other"));
    }
    if !call.functions.is_empty() && call.on != "receiver" {
        return Err(format!("{id}: on applies to methods only"));
    }
    if !matches!(call.on.as_str(), "receiver" | "any") && !call.on.starts_with('.') {
        return Err(format!("{id}: on must be receiver, any or .<attribute>"));
    }
    variant_of(&PARAMS, &call.params, &format!("{id}: params"))?;
    if let Some(dest) = call
        .dest
        .as_deref()
        .filter(|d| !matches!(*d, "one" | "slice"))
    {
        return Err(format!("{id}: dest {dest:?} is not one or slice"));
    }
    if let Some(names) = call
        .dest_names
        .as_deref()
        .filter(|n| !matches!(*n, "lower" | "snake"))
    {
        return Err(format!("{id}: dest-names {names:?} is not lower or snake"));
    }
    for behaviour in &call.behaviours {
        variant_of(&BEHAVIOURS, behaviour, &format!("{id}: behaviours"))?;
    }
    Ok(())
}

fn variant_of(
    known: &[(&str, &'static str)],
    name: &str,
    at: &str,
) -> Result<&'static str, String> {
    known
        .iter()
        .find(|(spelled, _)| *spelled == name)
        .map(|(_, variant)| *variant)
        .ok_or_else(|| {
            let names: Vec<&str> = known.iter().map(|(spelled, _)| *spelled).collect();
            format!("{at}: {name:?} is not one of {}", names.join(", "))
        })
}

fn provenances(file: &File) -> Vec<Provenance<'_>> {
    let head = &file.driver;
    let mut found = vec![Provenance {
        id: &head.id,
        reference: &head.reference,
        docs: &head.docs,
        versions: &head.versions,
        reasoning: &head.reasoning,
    }];
    found.extend(file.receivers.iter().map(|r| Provenance {
        id: &r.id,
        reference: &r.reference,
        docs: &r.docs,
        versions: &r.versions,
        reasoning: &r.reasoning,
    }));
    found.extend(file.calls.iter().map(|c| Provenance {
        id: &c.id,
        reference: &c.reference,
        docs: &c.docs,
        versions: &c.versions,
        reasoning: &c.reasoning,
    }));
    found.extend(file.values.iter().map(|v| Provenance {
        id: &v.id,
        reference: &v.reference,
        docs: &v.docs,
        versions: &v.versions,
        reasoning: &v.reasoning,
    }));
    found.extend(file.sends.iter().map(|s| Provenance {
        id: &s.id,
        reference: &s.reference,
        docs: &s.docs,
        versions: &s.versions,
        reasoning: &s.reasoning,
    }));
    found
}

fn check(entry: &Provenance<'_>, driver: &str) -> Result<(), String> {
    let id = entry.id;
    if id != driver
        && !id
            .strip_prefix(driver)
            .is_some_and(|rest| rest.starts_with('.'))
    {
        return Err(format!("{id}: an entry id must start with {driver:?}"));
    }
    let empty = [
        ("reference", entry.reference),
        ("versions", entry.versions),
        ("reasoning", entry.reasoning),
    ]
    .into_iter()
    .find(|(_, value)| value.trim().is_empty());
    if let Some((key, _)) = empty {
        return Err(format!("{id}: {key} is empty"));
    }
    if !entry.docs.starts_with("https://") {
        return Err(format!("{id}: docs must be an https:// link"));
    }
    Ok(())
}

fn entry_ids(file: &File) -> impl Iterator<Item = &str> {
    std::iter::once(file.driver.id.as_str())
        .chain(file.receivers.iter().map(|r| r.id.as_str()))
        .chain(file.calls.iter().map(|c| c.id.as_str()))
        .chain(file.values.iter().map(|v| v.id.as_str()))
        .chain(file.sends.iter().map(|s| s.id.as_str()))
}

fn host_json(drivers: &[Parsed], language: &str) -> String {
    let found: Vec<serde_json::Value> = drivers
        .iter()
        .filter(|driver| driver.file.driver.language == language)
        .map(|driver| {
            let head = &driver.file.driver;
            let calls: Vec<serde_json::Value> = driver
                .file
                .calls
                .iter()
                .map(|call| {
                    let packages = if call.packages.is_empty() {
                        vec![head.package.clone()]
                    } else {
                        call.packages.clone()
                    };
                    serde_json::json!({
                        "id": call.id,
                        "packages": packages,
                        "methods": call.methods,
                        "functions": call.functions,
                        "type": call.type_name.clone().unwrap_or_default(),
                        "dest": call.dest.clone().unwrap_or_default(),
                        "dest_names": call.dest_names.clone().unwrap_or_default(),
                        "behaviours": call.behaviours,
                    })
                })
                .collect();
            serde_json::json!({
                "name": driver.name,
                "calls": calls,
                "options": head.options,
                "rewriters": head.rewriters,
                "mappers": head.mappers,
                "nullable": head.nullable,
                "null_wrappers": head.null_wrappers,
            })
        })
        .collect();
    serde_json::json!({ "drivers": found }).to_string()
}

fn generate(drivers: &[Parsed]) -> String {
    let mut out = format!("static GO_JSON: &str = {:?};\n", host_json(drivers, "go"));
    out.push_str("static DRIVERS: &[Driver] = &[\n");
    for driver in drivers {
        let head = &driver.file.driver;
        let _ = writeln!(
            out,
            "    Driver {{\n        id: {:?},\n        name: {:?},\n        title: {:?},\n        language: Language::{},\n        package: {:?},\n        dialects: &{:?},\n        default: {},",
            head.id,
            driver.name,
            head.title.as_deref().unwrap_or(&head.package),
            driver.variant,
            head.package,
            head.dialects,
            head.default
        );
        head_tables(&mut out, head);
        receivers(&mut out, &driver.file.receivers);
        calls(&mut out, &driver.file.calls);
        out.push_str("        values: &[\n");
        for values in &driver.file.values {
            let lists = head.language == "go";
            let table = |entries: &toml::Table| -> Vec<(String, Vec<String>)> {
                entries
                    .iter()
                    .map(|(key, host)| {
                        let types = host_types(host, lists).unwrap_or_default();
                        (key.clone(), types.into_iter().map(String::from).collect())
                    })
                    .collect()
            };
            let classes: Vec<(&str, &str)> = values
                .classes
                .iter()
                .filter_map(|(class, host)| Some((class.as_str(), host.as_str()?)))
                .collect();
            let _ = writeln!(
                out,
                "            Values {{ id: {:?}, reads: &{}, arrays: &{}, binds: &{}, classes: &{classes:?}, otherwise: {:?}, baseline: {} }},",
                values.id,
                slices(&table(&values.reads)),
                slices(&table(&values.arrays)),
                slices(&table(&values.binds)),
                values.otherwise,
                values.baseline,
            );
        }
        out.push_str("        ],\n        sends: &[\n");
        for sends in &driver.file.sends {
            let _ = writeln!(
                out,
                "            Sends {{ id: {:?}, strict: &{:?} }},",
                sends.id, sends.strict
            );
        }
        out.push_str("        ],\n    },\n");
    }
    out.push_str("];\n");
    out
}

fn slices(entries: &[(String, Vec<String>)]) -> String {
    let spelled: Vec<String> = entries
        .iter()
        .map(|(key, types)| format!("({key:?}, &{types:?})"))
        .collect();
    format!("[{}]", spelled.join(", "))
}

fn variants(known: &[(&str, &'static str)], names: &[String], kind: &str) -> String {
    let spelled: Vec<String> = names
        .iter()
        .filter_map(|name| variant_of(known, name, "").ok())
        .map(|variant| format!("{kind}::{variant}"))
        .collect();
    format!("&[{}]", spelled.join(", "))
}

fn head_tables(out: &mut String, head: &Head) {
    let placeholders: Vec<String> = head
        .placeholders
        .iter()
        .filter_map(|(dialect, style)| {
            let variant = variant_of(&PLACEHOLDERS, style.as_str()?, "").ok()?;
            Some(format!("({dialect:?}, Placeholders::{variant})"))
        })
        .collect();
    let _ = writeln!(
        out,
        "        placeholders: &[{}],\n        behaviours: {},\n        via: &{:?},\n        rows: {:?},\n        typed_rows: {:?},",
        placeholders.join(", "),
        variants(&BEHAVIOURS, &head.behaviours, "Behaviour"),
        head.via,
        head.rows,
        head.typed_rows,
    );
}

fn receivers(out: &mut String, receivers: &[Receiver]) {
    out.push_str("        receivers: &[\n");
    for receiver in receivers {
        let _ = writeln!(
            out,
            "            Receiver {{ id: {:?}, classes: &{:?}, constructors: &{:?}, objects: &{:?} }},",
            receiver.id, receiver.classes, receiver.constructors, receiver.objects
        );
    }
    out.push_str("        ],\n");
}

fn calls(out: &mut String, calls: &[Call]) {
    out.push_str("        calls: &[\n");
    for call in calls {
        let on = match call.on.as_str() {
            "receiver" => "On::Receiver".to_string(),
            "any" => "On::Any".to_string(),
            attribute => format!("On::Attribute({:?})", &attribute[1..]),
        };
        let params = variant_of(&PARAMS, &call.params, "").unwrap_or_default();
        let _ = writeln!(
            out,
            "            Call {{ id: {:?}, methods: &{:?}, functions: &{:?}, on: {on}, query: {}, params: Params::{params}, keywords: &{:?}, rows: {}, builds_rows: {}, reads: {:?}, wraps: &{:?}, chained_reads: {}, behaviours: {} }},",
            call.id,
            call.methods,
            call.functions,
            call.query,
            call.keywords,
            call.rows,
            call.builds_rows,
            call.reads,
            call.wraps,
            call.chained_reads,
            variants(&BEHAVIOURS, &call.behaviours, "Behaviour"),
        );
    }
    out.push_str("        ],\n");
}
