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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    driver: Head,
    #[serde(default)]
    values: Vec<Values>,
    #[serde(default)]
    sends: Vec<Sends>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Head {
    id: String,
    language: String,
    package: String,
    dialects: Vec<String>,
    reference: String,
    docs: String,
    versions: String,
    reasoning: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Values {
    id: String,
    reads: toml::Table,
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
        if values.reads.is_empty() {
            return Err(format!("{}: reads is empty", values.id));
        }
        if let Some((sql, _)) = values.reads.iter().find(|(_, host)| !host.is_str()) {
            return Err(format!("{}: reads.{sql} is not a string", values.id));
        }
    }
    if let Some(sends) = file.sends.iter().find(|sends| sends.strict.is_empty()) {
        return Err(format!("{}: strict is empty", sends.id));
    }
    Ok(Parsed {
        name: name.to_string(),
        variant,
        file,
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
        .chain(file.values.iter().map(|v| v.id.as_str()))
        .chain(file.sends.iter().map(|s| s.id.as_str()))
}

fn generate(drivers: &[Parsed]) -> String {
    let mut out = String::from("static DRIVERS: &[Driver] = &[\n");
    for driver in drivers {
        let head = &driver.file.driver;
        let _ = writeln!(
            out,
            "    Driver {{\n        id: {:?},\n        name: {:?},\n        language: Language::{},\n        package: {:?},\n        dialects: &{:?},",
            head.id, driver.name, driver.variant, head.package, head.dialects
        );
        out.push_str("        values: &[\n");
        for values in &driver.file.values {
            let reads: Vec<(&str, &str)> = values
                .reads
                .iter()
                .filter_map(|(sql, host)| Some((sql.as_str(), host.as_str()?)))
                .collect();
            let _ = writeln!(
                out,
                "            Values {{ id: {:?}, reads: &{reads:?} }},",
                values.id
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
