//! Compiles the inference rules (`rules/README.md`), the rule patterns
//! (`patterns/README.md`) and the function catalogs into static data in `$OUT_DIR`, so
//! nothing is read or parsed at run time.

#![expect(
    clippy::disallowed_methods,
    clippy::panic,
    clippy::unwrap_used,
    reason = "reads the rules at compile time, failing the build"
)]

use std::path::{Path, PathBuf};
use std::{env, fs};

#[path = "functions/compile.rs"]
mod functions;
#[path = "rules/compile.rs"]
mod inference;
#[path = "patterns/compile.rs"]
mod patterns;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let crate_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = crate_dir.join("rules");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut paths = Vec::new();
    collect(&root, &mut paths);
    let files: Vec<(String, String)> = paths
        .into_iter()
        .map(|path| {
            println!("cargo:rerun-if-changed={}", path.display());
            let name = path.strip_prefix(&crate_dir).unwrap().display().to_string();
            let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
            (name.replace('\\', "/"), text)
        })
        .collect();
    let code = inference::compile(&files).unwrap_or_else(|e| panic!("inference rules: {e}"));
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("inference_rules.rs");
    fs::write(out, code).unwrap();
    fs::write(
        PathBuf::from(env::var("OUT_DIR").unwrap()).join("function_catalog.rs"),
        function_catalog(&crate_dir),
    )
    .unwrap();
    fs::write(
        PathBuf::from(env::var("OUT_DIR").unwrap()).join("rule_patterns.rs"),
        rule_patterns(&crate_dir),
    )
    .unwrap();
    let volatility = crate_dir.join("functions/postgres-volatility.txt");
    println!("cargo:rerun-if-changed={}", volatility.display());
    let text = fs::read_to_string(&volatility).unwrap();
    fs::write(
        PathBuf::from(env::var("OUT_DIR").unwrap()).join("pg_volatility.rs"),
        functions::volatility("functions/postgres-volatility.txt", &text)
            .unwrap_or_else(|e| panic!("volatility: {e}")),
    )
    .unwrap();
    let text = fs::read_to_string(crate_dir.join("functions/postgres-casts.txt")).unwrap();
    fs::write(
        PathBuf::from(env::var("OUT_DIR").unwrap()).join("pg_casts.rs"),
        functions::casts("functions/postgres-casts.txt", &text)
            .unwrap_or_else(|e| panic!("casts: {e}")),
    )
    .unwrap();
}

fn rule_patterns(crate_dir: &Path) -> String {
    let dir = crate_dir.join("patterns");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files: Vec<(String, String)> = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "toml")
        })
        .map(|path| {
            let text = fs::read_to_string(&path).unwrap();
            (path.display().to_string().replace('\\', "/"), text)
        })
        .collect();
    files.sort();
    patterns::compile(&files).unwrap_or_else(|e| panic!("rule patterns: {e}"))
}

const CATALOGS: &[&str] = &[
    "postgres",
    "duckdb",
    "mysql",
    "mariadb",
    "cockroachdb",
    "sqlite",
];

fn function_catalog(crate_dir: &Path) -> String {
    let dir = crate_dir.join("functions");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut code = String::new();
    for dialect in CATALOGS {
        let file = format!("functions/{dialect}.txt");
        let text =
            fs::read_to_string(crate_dir.join(&file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        let name = dialect.to_ascii_uppercase();
        code += &functions::compile(&file, &name, &text)
            .unwrap_or_else(|e| panic!("function catalog: {e}"));
    }
    code
}

fn collect(dir: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, files);
        } else if path.to_string_lossy().ends_with(".inference.toml")
            || path.ends_with("rules/dialects.toml")
        {
            files.push(path);
        }
    }
}
