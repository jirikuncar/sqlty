//! Compiles the driver definitions `drivers/<language>/<driver>.driver.toml` into
//! `$OUT_DIR/drivers.rs`, which `src/lib.rs` includes, so nothing is read at run time.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::{env, fs};

#[path = "compile.rs"]
mod compile;

fn main() -> Result<(), Box<dyn Error>> {
    let crate_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let definitions = crate_dir.join("drivers");
    println!("cargo:rerun-if-changed={}", definitions.display());
    let mut files = Vec::new();
    for path in definition_paths(&definitions)? {
        println!("cargo:rerun-if-changed={}", path.display());
        let name = path.strip_prefix(&crate_dir)?.display().to_string();
        files.push((name.replace('\\', "/"), fs::read_to_string(&path)?));
    }
    let code = compile::compile(&files).map_err(|e| format!("driver definitions: {e}"))?;
    fs::write(PathBuf::from(env::var("OUT_DIR")?).join("drivers.rs"), code)?;
    Ok(())
}

fn definition_paths(dir: &Path) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            found.extend(definition_paths(&path)?);
        } else if path.to_string_lossy().ends_with(".driver.toml") {
            found.push(path);
        }
    }
    found.sort();
    Ok(found)
}
