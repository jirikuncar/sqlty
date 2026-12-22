//! The dialect tables kept by hand: `rules/dialects.toml` and the MySQL parser's overrides.

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the tests read the crate's sources and run cargo metadata"
)]

use sqlty_sql::Dialect;

#[test]
fn extending_dialects_are_flavors_or_sqlparser_dialects() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/rules/dialects.toml"))
        .unwrap();
    let dialects: toml::Table = text.parse().unwrap();
    let extending = |name: &str| {
        matches!(
            name.parse::<Dialect>(),
            Ok(dialect @ (Dialect::Other(_) | Dialect::MARIADB | Dialect::COCKROACHDB))
                if dialect.name() == name
        )
    };
    assert!(!dialects.is_empty());
    for name in dialects.keys() {
        assert!(extending(name), "{name}");
    }
    for name in ["postgres", "tsql", "Generic", "nope"] {
        assert!(!extending(name), "{name}");
    }
}

#[test]
fn mysql_forwards_every_override() {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    let metadata = std::process::Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--manifest-path"])
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))
        .output()
        .unwrap();
    let metadata = String::from_utf8(metadata.stdout).unwrap();
    let manifest =
        regex::Regex::new(r#""manifest_path":"([^"]*[/\\]sqlparser-[0-9.]+[/\\]Cargo\.toml)""#)
            .unwrap()
            .captures(&metadata)
            .unwrap()[1]
            .replace("\\\\", "\\");
    let source = std::fs::read_to_string(
        std::path::Path::new(&manifest).with_file_name("src/dialect/mysql.rs"),
    )
    .unwrap();
    let ours = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/analyzer/dialect.rs"
    ))
    .unwrap();
    let block = |text: &str, start: &str| {
        let start = text.find(start).unwrap();
        text[start..start + text[start..].find("\n}\n").unwrap()].to_string()
    };
    let names = |block: &str, pattern: &str| -> Vec<String> {
        regex::Regex::new(pattern)
            .unwrap()
            .captures_iter(block)
            .map(|c| c[1].to_string())
            .filter(|name| name != "get_next_precedence")
            .collect()
    };
    let overridden = names(
        &block(&source, "impl Dialect for MySqlDialect {"),
        r"(?m)^    fn (\w+)",
    );
    let forwarded = names(&block(&ours, "\nforward! {"), r"(?m)^    (\w+)\(");
    assert!(!forwarded.is_empty());
    assert_eq!(overridden, forwarded);
}
