//! Compiles the driver definitions `drivers/<language>/<driver>.driver.toml` into
//! `$OUT_DIR/drivers.rs`, which `src/lib.rs` includes, so nothing is read at run time.

#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "reads the definitions at compile time, failing the build"
)]

use std::path::{Path, PathBuf};
use std::{env, fs};

#[path = "compile.rs"]
mod compile;

fn main() {
    let crate_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = crate_dir.join("drivers");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut paths = Vec::new();
    collect(&root, &mut paths);
    paths.sort();
    let files: Vec<(String, String)> = paths
        .iter()
        .map(|path| {
            println!("cargo:rerun-if-changed={}", path.display());
            let name = path.strip_prefix(&crate_dir).unwrap().display().to_string();
            let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("{name}: {e}"));
            (name.replace('\\', "/"), text)
        })
        .collect();
    let code = compile::compile(&files).unwrap_or_else(|e| panic!("driver definitions: {e}"));
    fs::write(
        PathBuf::from(env::var("OUT_DIR").unwrap()).join("drivers.rs"),
        code,
    )
    .unwrap();
}

fn collect(dir: &Path, paths: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, paths);
        } else if path.to_string_lossy().ends_with(".driver.toml") {
            paths.push(path);
        }
    }
}
