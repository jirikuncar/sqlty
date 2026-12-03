//! What a host that reads the configuration compiles.

use std::collections::BTreeSet;

#[test]
#[expect(clippy::disallowed_types, reason = "test runs cargo tree")]
fn needs_no_python_parser_and_few_crates() {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    let tree = std::process::Command::new(cargo)
        .args([
            "tree", "-e", "normal", "--prefix", "none", "--target", "all",
        ])
        .args(["-p", "sqlty-config", "--manifest-path"])
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))
        .output()
        .unwrap();
    assert!(
        tree.status.success(),
        "{}",
        String::from_utf8_lossy(&tree.stderr)
    );
    let crates: BTreeSet<String> = String::from_utf8(tree.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| line.split_whitespace().next().map(str::to_string))
        .collect();
    assert!(
        !crates.iter().any(|name| name.starts_with("ruff")),
        "{crates:?}"
    );
    assert!(crates.len() <= 45, "{} crates: {crates:?}", crates.len());
}
