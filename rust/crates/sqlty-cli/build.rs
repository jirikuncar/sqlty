//! Embeds the Agent Skills of `skills/`, so `sqlty skill` prints those of its own version
//! wherever sqlty is installed, and the commit it is built from for `sqlty version`.

#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "a failing build script panics"
)]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

fn main() {
    fs::write(
        Path::new(&env::var("OUT_DIR").unwrap()).join("embedded.rs"),
        embed("skills", "SKILLS"),
    )
    .unwrap();
    commit();
}

fn commit() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../..");
    if !root.join(".git").exists() {
        return;
    }
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(&root)
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| String::from_utf8(output.stdout).ok())
    };
    for file in ["HEAD", "logs/HEAD"] {
        if let Some(path) = git(&["rev-parse", "--path-format=absolute", "--git-path", file]) {
            if Path::new(path.trim()).exists() {
                println!("cargo:rerun-if-changed={}", path.trim());
            }
        }
    }
    if let Some(log) = git(&["log", "-1", "--format=%H %cs"]) {
        if let Some((hash, date)) = log.trim().split_once(' ') {
            println!("cargo:rustc-env=SQLTY_COMMIT_HASH={hash}");
            println!("cargo:rustc-env=SQLTY_COMMIT_DATE={date}");
        }
    }
}

fn embed(dir: &str, name: &str) -> String {
    let crate_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = if crate_dir.join(dir).is_dir() {
        crate_dir.join(dir)
    } else {
        crate_dir.join("../../..").join(dir)
    };
    let root = root
        .canonicalize()
        .unwrap_or_else(|e| panic!("{}: {e}", root.display()));
    let mut files = Vec::new();
    collect(&root, &mut files);
    files.sort();
    let mut out =
        format!("/// The files of `{dir}/`, by path.\npub static {name}: &[(&str, &str)] = &[\n");
    for file in &files {
        let relative = file
            .strip_prefix(&root)
            .unwrap()
            .to_str()
            .unwrap()
            .replace('\\', "/");
        writeln!(
            out,
            "    ({relative:?}, include_str!({:?})),",
            file.to_str().unwrap()
        )
        .unwrap();
    }
    out.push_str("];\n");
    out
}

fn collect(dir: &Path, files: &mut Vec<PathBuf>) {
    println!("cargo:rerun-if-changed={}", dir.display());
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, files);
        } else {
            println!("cargo:rerun-if-changed={}", path.display());
            files.push(path);
        }
    }
}
